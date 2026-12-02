import { create } from "zustand";
import type { Conversation, SshConfigAlias, SshHostConfig, SshHostSummary } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/core/errors";
import { logWarn } from "@/core/log";

/** Which SSH host each conversation works on, from the conversation records; absent is local. */
function bindingsOf(conversations: Conversation[]): Record<string, string> {
  return Object.fromEntries(conversations.flatMap((c) => (c.sshProfileId ? [[c.id, c.sshProfileId]] : [])));
}

export interface ConnectServerInput {
  alias: string;
  label: string;
  readOnlyMode: boolean;
  remoteDir: string;
}

interface SshStore {
  profiles: SshHostSummary[];
  aliases: SshConfigAlias[];
  /** Why the saved servers could not be listed. */
  loadError: string | null;
  /** Why the conversations' server bindings could not be read; while set, a conversation's environment is unknown. */
  bindingsError: string | null;
  aliasError: string | null;
  /** conversation id -> SSH profile id, as stored on each conversation by the backend. */
  bindings: Record<string, string>;
  /** Loads the saved servers and every conversation's server binding, each on its own so one failure never hides the other. */
  load: () => Promise<void>;
  loadAliases: () => Promise<void>;
  upsert: (summary: SshHostSummary) => void;
  save: (profile: SshHostConfig) => Promise<SshHostSummary>;
  remove: (profileId: string) => Promise<void>;
  connect: (profileId: string, readOnlyMode: boolean) => Promise<SshHostSummary>;
  disconnect: (profileId: string) => Promise<SshHostSummary>;
  setRemoteDir: (profileId: string, remoteDir: string | null) => Promise<SshHostSummary>;
  addForward: (profileId: string, localPort: number, remotePort: number) => Promise<SshHostSummary>;
  cancelForward: (profileId: string, localPort: number, remotePort: number) => Promise<SshHostSummary>;
  /** Saves a new server (or reuses the saved one with the same destination), connects it and sets its directory. */
  connectServer: (input: ConnectServerInput) => Promise<SshHostSummary>;
  /**
   * Moves a conversation to `profileId` (or back to local with null). A host no other
   * conversation uses any more is disconnected, which ends its remote commands and forwards;
   * the disconnected summary is returned so the caller can say so.
   */
  bind: (conversationId: string, profileId: string | null) => Promise<SshHostSummary | null>;
  /**
   * Records that the backend already moved the conversation to local (binding a local folder
   * does that in the same step) and releases the host like `bind` does.
   */
  boundLocally: (conversationId: string) => Promise<SshHostSummary | null>;
}

const configOf = (summary: SshHostSummary, change: Partial<SshHostConfig> = {}): SshHostConfig => ({
  id: summary.id, alias: summary.alias, label: summary.label, readOnlyMode: summary.readOnlyMode,
  updatedAt: summary.updatedAt, remoteDir: summary.remoteDir ?? null, ...change,
});

export const useSshStore = create<SshStore>((set, get) => {
  const apply = (summary: SshHostSummary) => { get().upsert(summary); return summary; };
  /** Mirrors a stored binding; a host no other conversation uses any more is disconnected. */
  const applyBinding = async (conversationId: string, profileId: string | null) => {
    const previous = get().bindings[conversationId] ?? null;
    const bindings = { ...get().bindings };
    if (profileId) bindings[conversationId] = profileId; else delete bindings[conversationId];
    set({ bindings });
    if (!previous || previous === profileId || Object.values(bindings).includes(previous)) return null;
    const host = get().profiles.find((p) => p.id === previous);
    if (!host || (host.state !== "connected" && host.state !== "reconnecting")) return null;
    return get().disconnect(previous);
  };
  return {
    profiles: [],
    aliases: [],
    loadError: null,
    bindingsError: null,
    aliasError: null,
    bindings: {},
    async load() {
      await Promise.all([
        ipc.listSshProfiles().then((profiles) => set({ profiles, loadError: null }), (err: unknown) => {
          logWarn("ssh", "list_profiles_failed", err);
          set({ loadError: extractErrorMessage(err) });
        }),
        ipc.listConversations(null).then((conversations) => set({ bindings: bindingsOf(conversations), bindingsError: null }), (err: unknown) => {
          logWarn("ssh", "list_bindings_failed", err);
          set({ bindingsError: extractErrorMessage(err) });
        }),
      ]);
    },
    async loadAliases() {
      try {
        set({ aliases: await ipc.listSshConfigAliases(), aliasError: null });
      } catch (err) {
        logWarn("ssh", "list_config_aliases_failed", err);
        set({ aliasError: extractErrorMessage(err) });
      }
    },
    upsert(summary) {
      set((state) => {
        const index = state.profiles.findIndex((p) => p.id === summary.id);
        if (index === -1) return { profiles: [...state.profiles, summary] };
        const profiles = [...state.profiles];
        profiles[index] = summary;
        return { profiles };
      });
    },
    async save(profile) { return apply(await ipc.saveSshProfile(profile)); },
    async remove(profileId) {
      const host = get().profiles.find((p) => p.id === profileId);
      if (host && (host.state === "connected" || host.state === "reconnecting")) await get().disconnect(profileId);
      await ipc.deleteSshProfile(profileId);
      // The backend makes the deleted server's conversations local; mirror that here.
      set((state) => ({
        profiles: state.profiles.filter((p) => p.id !== profileId),
        bindings: Object.fromEntries(Object.entries(state.bindings).filter(([, id]) => id !== profileId)),
      }));
    },
    async connect(profileId, readOnlyMode) {
      return apply(await ipc.connectSshProfile({ profileId, readOnlyMode }));
    },
    async disconnect(profileId) { return apply(await ipc.disconnectSshProfile(profileId)); },
    async setRemoteDir(profileId, remoteDir) {
      return apply(await ipc.setSshRemoteDir({ profileId, remoteDir }));
    },
    async addForward(profileId, localPort, remotePort) {
      return apply(await ipc.addSshPortForward({ profileId, localPort, remotePort }));
    },
    async cancelForward(profileId, localPort, remotePort) {
      return apply(await ipc.cancelSshPortForward({ profileId, localPort, remotePort }));
    },
    async connectServer({ alias, label, readOnlyMode, remoteDir }) {
      const existing = get().profiles.find((p) => p.alias === alias);
      const saved = await get().save(existing
        ? configOf(existing, { readOnlyMode, label: label.trim() || existing.label })
        : { id: "", alias, label: label.trim() || alias, readOnlyMode, updatedAt: new Date().toISOString(), remoteDir: null });
      const connected = await get().connect(saved.id, readOnlyMode);
      return remoteDir.trim() ? get().setRemoteDir(saved.id, remoteDir.trim()) : connected;
    },
    async bind(conversationId, profileId) {
      // Stored on the conversation first: a failure throws to the caller and changes nothing here.
      const stored = await ipc.bindConversationSsh({ conversationId, profileId });
      return applyBinding(conversationId, stored.sshProfileId ?? null);
    },
    async boundLocally(conversationId) { return applyBinding(conversationId, null); },
  };
});

export { configOf as sshHostConfigOf };
