import { useCallback, type SetStateAction } from "react";
import type { ConversationTreeView } from "@/core/bindings";
import { parseAppError, type ShowToast } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";

/** `AppError::Cancelled`. */
const CANCELLED_CODE = "RUN-499";
/** Every message is among the ones compaction keeps. */
const NOTHING_TO_COMPACT_CODE = "CTX-026";

interface Params {
  setTreeView: (update: SetStateAction<ConversationTreeView | null>, conversationId?: string) => void;
  showToast: ShowToast;
}

/**
 * Compacting by hand (CTX-UX-01): `/compact [instructions]` in the Composer and the compact
 * button go through `compact`, the one `compact_conversation` command, and each of its four
 * outcomes is reported here. `compact` resolves `true` when the request was handled (compacted,
 * nothing to compact, or stopped), `false` when it failed.
 */
export function useCompactionActions({ setTreeView, showToast }: Params) {
  const { t } = useI18n();

  const compact = useCallback(
    async (conversationId: string | null, instructions: string | null): Promise<boolean> => {
      if (!conversationId) {
        showToast(t("toast.compactionNothing"));
        return true;
      }
      try {
        const view = await ipc.compactConversation({ conversationId, instructions });
        setTreeView(view, conversationId);
        showToast(t("toast.compactionDone", { tokens: view.budget.totalContextTokens.toLocaleString() }));
        return true;
      } catch (err) {
        const { code } = parseAppError(err);
        if (code === CANCELLED_CODE) {
          showToast(t("toast.compactionCancelled"));
          return true;
        }
        if (code === NOTHING_TO_COMPACT_CODE) {
          showToast(t("toast.compactionNothing"));
          return true;
        }
        showToast(err, "error");
        return false;
      }
    },
    [setTreeView, showToast, t],
  );

  const cancel = useCallback(
    async (conversationId: string) => {
      try {
        // `false`: it ended before the stop arrived; its own outcome is already reported.
        await ipc.cancelCompaction(conversationId);
      } catch (err) {
        showToast(err, "error");
      }
    },
    [showToast],
  );

  return { compact, cancel };
}
