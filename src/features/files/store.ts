import { create } from "zustand";
import type { WorkspaceFileContent, WorkspaceFileEntry } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/core/errors";

export interface FileDocument {
  saved: WorkspaceFileContent;
  draft: string;
  /** Origin of content read from an SSH host (`ssh://alias/abs/path`): untrusted remote data. */
  untrustedSource?: string;
}

interface FileSession {
  directories: Record<string, WorkspaceFileEntry[]>;
  expanded: string[];
  selected: string | null;
  documents: Record<string, FileDocument>;
  loading: string[];
  saving: string | null;
  error: string | null;
}

/**
 * `committed` scopes read the last commit: a separate read-only session per conversation.
 * `remoteProfileId` scopes browse and read the SSH host's remote folder; they are read-only.
 */
export interface FileScope { key: string; conversationId: string; committed?: boolean; remoteProfileId?: string | null }

interface FileStore {
  sessions: Record<string, FileSession>;
  loadDirectory: (scope: FileScope, path: string) => Promise<void>;
  toggleDirectory: (scope: FileScope, path: string) => Promise<void>;
  openFile: (scope: FileScope, path: string, reload?: boolean) => Promise<void>;
  edit: (scope: FileScope, path: string, draft: string) => void;
  save: (scope: FileScope, path: string) => Promise<boolean>;
  forgetPath: (scope: FileScope, path: string) => void;
}

export const EMPTY_FILE_SESSION: FileSession = {
  directories: {}, expanded: [""], selected: null, documents: {}, loading: [], saving: null, error: null,
};

export const useFilesStore = create<FileStore>((set, get) => {
  const update = (scope: FileScope, change: (session: FileSession) => FileSession) => {
    set((state) => ({ sessions: {
      ...state.sessions, [scope.key]: change(state.sessions[scope.key] ?? EMPTY_FILE_SESSION),
    } }));
  };
  return {
    sessions: {},
    async loadDirectory(scope, path) {
      const marker = `directory:${path}`;
      if (get().sessions[scope.key]?.loading.includes(marker)) return;
      update(scope, (s) => ({ ...s, loading: [...s.loading, marker], error: null }));
      const listing = scope.remoteProfileId
        ? ipc.listSshRemoteDir({ profileId: scope.remoteProfileId, path: path || null }).then((result) => result.entries)
        : ipc.listWorkspaceEntries(scope.conversationId, path, scope.committed ?? null);
      await listing.then(
        (entries) => update(scope, (s) => ({ ...s, directories: { ...s.directories, [path]: entries } })),
        (error: unknown) => update(scope, (s) => ({ ...s, error: extractErrorMessage(error) })),
      );
      update(scope, (s) => ({ ...s, loading: s.loading.filter((item) => item !== marker) }));
    },
    async toggleDirectory(scope, path) {
      const session = get().sessions[scope.key] ?? EMPTY_FILE_SESSION;
      const expanded = session.expanded.includes(path);
      update(scope, (s) => ({ ...s, expanded: expanded ? s.expanded.filter((p) => p !== path) : [...s.expanded, path] }));
      if (!expanded) await get().loadDirectory(scope, path);
    },
    async openFile(scope, path, reload = false) {
      const session = get().sessions[scope.key] ?? EMPTY_FILE_SESSION;
      update(scope, (s) => ({ ...s, selected: path, error: null }));
      if (session.documents[path] && !reload) return;
      const marker = `file:${path}`;
      if (session.loading.includes(marker)) return;
      const draftAtStart = session.documents[path]?.draft;
      update(scope, (s) => ({ ...s, loading: [...s.loading, marker] }));
      const read = scope.remoteProfileId
        ? ipc.readSshRemoteFile({ profileId: scope.remoteProfileId, path }).then((remote) => ({ file: remote.file, untrustedSource: remote.untrustedSource }))
        : ipc.readWorkspaceFile(scope.conversationId, path, scope.committed ?? null).then((file) => ({ file, untrustedSource: undefined }));
      await read.then(
        ({ file, untrustedSource }) => update(scope, (s) => {
          const currentDraft = s.documents[path]?.draft;
          return { ...s, documents: { ...s.documents, [path]: {
            saved: file, untrustedSource,
            draft: currentDraft !== undefined && currentDraft !== draftAtStart ? currentDraft : file.content,
          } } };
        }),
        (error: unknown) => update(scope, (s) => ({ ...s, error: extractErrorMessage(error) })),
      );
      update(scope, (s) => ({ ...s, loading: s.loading.filter((item) => item !== marker) }));
    },
    edit(scope, path, draft) {
      update(scope, (s) => {
        const document = s.documents[path];
        if (!document) return s;
        return { ...s, documents: { ...s.documents, [path]: { ...document, draft } } };
      });
    },
    async save(scope, path) {
      const session = get().sessions[scope.key];
      const document = session?.documents[path];
      if (scope.committed || scope.remoteProfileId || !document || session.saving || session.loading.includes(`file:${path}`) || document.saved.isBinary || document.saved.truncated) return false;
      const draft = document.draft;
      update(scope, (s) => ({ ...s, saving: path, error: null }));
      const success = await ipc.writeWorkspaceFile(scope.conversationId, path, draft, document.saved.revision).then(
        (saved) => {
          update(scope, (s) => ({ ...s, documents: { ...s.documents, [path]: {
            saved, draft: s.documents[path]?.draft ?? draft,
          } } }));
          return true;
        },
        (error: unknown) => {
          update(scope, (s) => ({ ...s, error: extractErrorMessage(error) }));
          return false;
        },
      );
      update(scope, (s) => ({ ...s, saving: null }));
      return success;
    },
    forgetPath(scope, path) {
      update(scope, (s) => ({ ...s,
        selected: s.selected === path || s.selected?.startsWith(`${path}/`) ? null : s.selected,
        documents: Object.fromEntries(Object.entries(s.documents).filter(([p]) => p !== path && !p.startsWith(`${path}/`))),
        directories: {}, expanded: [""],
      }));
    },
  };
});
