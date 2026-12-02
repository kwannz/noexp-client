import type { SetStateAction } from "react";
import { create } from "zustand";
import type { AskRequest } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

/**
 * The one owner of the requests waiting for the user's answer. The backend blocks a run until
 * each is answered, so a failed read is never shown as "nothing to approve": it is logged, kept
 * in `loadError` for the approval area to show, and `load()` retries it.
 */
interface PendingAsksStore {
  asks: AskRequest[];
  /** Why the waiting requests could not be read; while set, the list above may be incomplete. */
  loadError: string | null;
  setAsks: (update: SetStateAction<AskRequest[]>) => void;
  /** Reads the waiting requests from the backend; never rejects, a failure lands in `loadError`. */
  load: () => Promise<void>;
}

export const usePendingAsks = create<PendingAsksStore>((set, get) => ({
  asks: [],
  loadError: null,
  setAsks(update) {
    set({ asks: typeof update === "function" ? update(get().asks) : update });
  },
  async load() {
    try {
      const asks = await ipc.listPendingAsks();
      set({ asks, loadError: null });
    } catch (err) {
      logWarn("ask", "list_pending_asks_failed", err);
      set({ loadError: extractErrorMessage(err) });
    }
  },
}));
