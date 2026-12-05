// 职责：统一持有待确认请求，并协调初始快照与实时审批事件。
// 边界与依赖：仅通过公共传输读取服务端状态，由事件入口更新请求列表。
// 核心不变量：过期快照必须重新读取，不能删除新请求或复活已解决请求；读取失败明确展示。
import type { SetStateAction } from "react";
import { create } from "zustand";
import type { AskRequest } from "@/core/bindings";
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
  loadError: unknown;
  setAsks: (update: SetStateAction<AskRequest[]>) => void;
  /** Reads the waiting requests from the backend; never rejects, a failure lands in `loadError`. */
  load: () => Promise<void>;
}

export const usePendingAsks = create<PendingAsksStore>((set, get) => {
  let loadGeneration = 0;
  let eventRevision = 0;
  return {
    asks: [],
    loadError: null,
    setAsks(update) {
      eventRevision += 1;
      set({ asks: typeof update === "function" ? update(get().asks) : update });
    },
    async load() {
      const generation = ++loadGeneration;
      try {
        while (generation === loadGeneration) {
          const revision = eventRevision;
          const asks = await ipc.listPendingAsks();
          if (generation !== loadGeneration) return;
          // Re-read instead of dropping the snapshot: it may contain older requests absent locally.
          if (revision !== eventRevision) continue;
          set({ asks, loadError: null });
          return;
        }
      } catch (err) {
        logWarn("ask", "list_pending_asks_failed", err);
        if (generation === loadGeneration) set({ loadError: err });
      }
    },
  };
});
