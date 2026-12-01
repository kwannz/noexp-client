import { useCallback, type Dispatch, type SetStateAction } from "react";
import type {
  ConversationTreeView,
  SshConfigAlias,
  SshExecResult,
  SshHostConfig,
  SshHostSummary,
} from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/ui/utils";

interface UseSshWorkspaceActionsParams {
  activeConvId: string | null;
  setTreeView: Dispatch<SetStateAction<ConversationTreeView | null>>;
  setSshProfiles: Dispatch<SetStateAction<SshHostSummary[]>>;
  activeSshProfileId: string | null;
  setActiveSshProfileId: Dispatch<SetStateAction<string | null>>;
  showToast: (
    text: string,
    kind?: "info" | "error",
    meta?: { err?: unknown; runId?: string | null },
  ) => void;
}

export function useSshWorkspaceActions({
  activeConvId,
  setTreeView,
  setSshProfiles,
  activeSshProfileId,
  setActiveSshProfileId,
  showToast,
}: UseSshWorkspaceActionsParams) {
  const { t } = useI18n();
  const handleListSshConfigAliases = useCallback(async (): Promise<
    SshConfigAlias[]
  > => {
    try {
      return await ipc.listSshConfigAliases();
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
      return [];
    }
  }, [showToast]);

  const handleSaveSshProfile = async (profile: SshHostConfig) => {
    try {
      const saved = await ipc.saveSshProfile(profile);
      setSshProfiles((prev) => {
        const idx = prev.findIndex((p) => p.id === saved.id);
        if (idx === -1) return [...prev, saved];
        const copy = [...prev];
        copy[idx] = saved;
        return copy;
      });
      setActiveSshProfileId(saved.id);
      showToast(`Saved host "${saved.label}"`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleDeleteSshProfile = async (profileId: string) => {
    try {
      await ipc.deleteSshProfile(profileId);
      setSshProfiles((prev) => {
        const next = prev.filter((p) => p.id !== profileId);
        if (activeSshProfileId === profileId) {
          setActiveSshProfileId(next[0]?.id ?? null);
        }
        return next;
      });
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleConnectSshProfile = async (
    profileId: string,
    readOnlyMode: boolean,
  ) => {
    try {
      const updated = await ipc.connectSshProfile({ profileId, readOnlyMode });
      setSshProfiles((prev) =>
        prev.map((p) => (p.id === updated.id ? updated : p)),
      );
      showToast(`SSH ${updated.label}: ${updated.state}`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleDisconnectSshProfile = async (profileId: string) => {
    try {
      const updated = await ipc.disconnectSshProfile(profileId);
      setSshProfiles((prev) =>
        prev.map((p) => (p.id === updated.id ? updated : p)),
      );
      showToast(`Disconnected ${updated.label}`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleAddSshPortForward = async (
    profileId: string,
    localPort: number,
    remotePort: number,
  ) => {
    try {
      const updated = await ipc.addSshPortForward({
        profileId,
        localPort,
        remotePort,
      });
      setSshProfiles((prev) =>
        prev.map((p) => (p.id === updated.id ? updated : p)),
      );
      const matched = updated.forwards.find(
        (f) => f.remotePort === remotePort && (f.localPort === localPort || f.requestedLocalPort === localPort),
      );
      if (matched?.notice) {
        showToast(matched.notice);
      } else {
        showToast(
          t("ssh.portForwards.forwardedToast", {
            localPort: matched?.localPort ?? localPort,
            remotePort,
          }),
        );
      }
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleCancelSshPortForward = async (
    profileId: string,
    localPort: number,
    remotePort: number,
  ) => {
    try {
      const updated = await ipc.cancelSshPortForward({
        profileId,
        localPort,
        remotePort,
      });
      setSshProfiles((prev) =>
        prev.map((p) => (p.id === updated.id ? updated : p)),
      );
      showToast(
        t("ssh.portForwards.cancelledToast", { localPort, remotePort }),
      );
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleExecuteSshCommand = async (
    profileId: string,
    command: string,
  ): Promise<SshExecResult | null> => {
    try {
      const res = await ipc.executeSshCommand({
        conversationId: activeConvId,
        profileId,
        command,
      });
      if (activeConvId) {
        const budget = await ipc.getTokenBudget(activeConvId);
        setTreeView((prev) => (prev ? { ...prev, budget } : prev));
      }
      return res;
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
      return null;
    }
  };

  return {
    handleListSshConfigAliases,
    handleSaveSshProfile,
    handleDeleteSshProfile,
    handleConnectSshProfile,
    handleDisconnectSshProfile,
    handleAddSshPortForward,
    handleCancelSshPortForward,
    handleExecuteSshCommand,
  };
}
