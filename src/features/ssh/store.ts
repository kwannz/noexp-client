/**
 * 职责：SSH 远端主机配置、连接生命周期、端口转发及会话绑定映射（`conversationId -> profileId`）的唯一状态源。
 * 边界与依赖：依赖 `zustand`、`@/core/bindings`、`@/core/transport` 与 `@/core/log`。
 * 核心不变量/约束：加载主机列表与会话绑定彼此独立容错（`loadError`/`bindingsError` 分离）；最后一个绑定会话释放主机时自动断开连接与转发。
 */
import { create } from "zustand";
import type { Conversation, SshConfigAlias, SshHostConfig, SshHostSummary } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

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
  loadError: unknown;
  bindingsError: unknown;
  aliasError: unknown;
  bindings: Record<string, string>;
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
  connectServer: (input: ConnectServerInput) => Promise<SshHostSummary>;
  bind: (conversationId: string, profileId: string | null) => Promise<SshHostSummary | null>;
  boundLocally: (conversationId: string) => Promise<SshHostSummary | null>;
}

export const sshHostConfigOf = (summary: SshHostSummary, change: Partial<SshHostConfig> = {}): SshHostConfig => ({
  id: summary.id,
  alias: summary.alias,
  label: summary.label,
  readOnlyMode: summary.readOnlyMode,
  updatedAt: summary.updatedAt,
  remoteDir: summary.remoteDir ?? null,
  ...change,
});

export const useSshStore = create<SshStore>((set, get) => {
  const apply = (summary: SshHostSummary) => {
    get().upsert(summary);
    return summary;
  };
  const applyBinding = async (conversationId: string, profileId: string | null) => {
    const previous = get().bindings[conversationId] ?? null;
    const bindings = { ...get().bindings };
    if (profileId) bindings[conversationId] = profileId;
    else delete bindings[conversationId];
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
        ipc.listSshProfiles().then(
          (profiles) => set({ profiles, loadError: null }),
          (err: unknown) => {
            logWarn("ssh", "list_profiles_failed", err);
            set({ loadError: err });
          },
        ),
        ipc.listConversations(null).then(
          (conversations) => set({ bindings: bindingsOf(conversations), bindingsError: null }),
          (err: unknown) => {
            logWarn("ssh", "list_bindings_failed", err);
            set({ bindingsError: err });
          },
        ),
      ]);
    },
    async loadAliases() {
      try {
        set({ aliases: await ipc.listSshConfigAliases(), aliasError: null });
      } catch (err) {
        logWarn("ssh", "list_config_aliases_failed", err);
        set({ aliasError: err });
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
    save: async (profile) => apply(await ipc.saveSshProfile(profile)),
    async remove(profileId) {
      const host = get().profiles.find((p) => p.id === profileId);
      if (host && (host.state === "connected" || host.state === "reconnecting")) await get().disconnect(profileId);
      await ipc.deleteSshProfile(profileId);
      set((state) => ({
        profiles: state.profiles.filter((p) => p.id !== profileId),
        bindings: Object.fromEntries(Object.entries(state.bindings).filter(([, id]) => id !== profileId)),
      }));
    },
    connect: async (profileId, readOnlyMode) => apply(await ipc.connectSshProfile({ profileId, readOnlyMode })),
    disconnect: async (profileId) => apply(await ipc.disconnectSshProfile(profileId)),
    setRemoteDir: async (profileId, remoteDir) => apply(await ipc.setSshRemoteDir({ profileId, remoteDir })),
    addForward: async (profileId, localPort, remotePort) => apply(await ipc.addSshPortForward({ profileId, localPort, remotePort })),
    cancelForward: async (profileId, localPort, remotePort) => apply(await ipc.cancelSshPortForward({ profileId, localPort, remotePort })),
    async connectServer({ alias, label, readOnlyMode, remoteDir }) {
      const existing = get().profiles.find((p) => p.alias === alias);
      const saved = await get().save(
        existing
          ? sshHostConfigOf(existing, { readOnlyMode, label: label.trim() || existing.label })
          : { id: "", alias, label: label.trim() || alias, readOnlyMode, updatedAt: new Date().toISOString(), remoteDir: null },
      );
      const connected = await get().connect(saved.id, readOnlyMode);
      return remoteDir.trim() ? get().setRemoteDir(saved.id, remoteDir.trim()) : connected;
    },
    async bind(conversationId, profileId) {
      const stored = await ipc.bindConversationSsh({ conversationId, profileId });
      return applyBinding(conversationId, stored.sshProfileId ?? null);
    },
    boundLocally: (conversationId) => applyBinding(conversationId, null),
  };
});
