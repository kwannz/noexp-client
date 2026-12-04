/**
 * 职责：提供带单调请求代际防乱序覆写（race-safe generation guard）的泛型 Zustand 资源状态库工厂。
 * 边界与依赖：仅依赖 `zustand`，不持有任何抽屉开关状态（`open`/`drawerOpen` 归 `useLayoutStore` 唯一所有）。
 * 核心不变量/约束：并发 `runLoad` 仅最后发起的一代可落库 `loading: false` 与结果，过期响应静默丢弃；`runSave` 统一管理 `saving`/`error`/`notice`，零 `as` 类型断言。
 */
import { create, type StateCreator, type StoreApi, type UseBoundStore } from "zustand";

export interface ResourceFeedbackState {
  loading: boolean;
  saving: boolean;
  error: unknown;
  notice: string | null;
  clearFeedback: () => void;
}

export interface ResourceHelpers<TState> {
  set: Parameters<StateCreator<TState & ResourceFeedbackState>>[0];
  get: Parameters<StateCreator<TState & ResourceFeedbackState>>[1];
  runLoad: (
    task: (isCurrent: () => boolean) => Promise<Partial<TState & ResourceFeedbackState> | void>,
  ) => Promise<void>;
  runSave: <R>(
    task: () => Promise<{
      result: R;
      patch?: Partial<TState & ResourceFeedbackState>;
      notice?: string | null;
    }>,
    fallback: R,
  ) => Promise<R>;
}

export function createResourceStore<TState extends object>(
  build: (helpers: ResourceHelpers<TState>) => TState,
): UseBoundStore<StoreApi<TState & ResourceFeedbackState>> {
  return create<TState & ResourceFeedbackState>((set, get) => {
    let loadGen = 0;

    const runLoad: ResourceHelpers<TState>["runLoad"] = async (task) => {
      const gen = ++loadGen;
      const isCurrent = () => gen === loadGen;
      set((prev) => ({ ...prev, loading: true, error: null }));
      try {
        const patch = await task(isCurrent);
        if (isCurrent()) {
          set((prev) => ({ ...prev, ...(patch ?? {}), loading: false }));
        }
      } catch (err) {
        if (isCurrent()) {
          set((prev) => ({ ...prev, error: err, loading: false }));
        }
      }
    };

    const runSave: ResourceHelpers<TState>["runSave"] = async (task, fallback) => {
      set((prev) => ({ ...prev, saving: true, error: null, notice: null }));
      try {
        const { result, patch, notice } = await task();
        set((prev) => ({ ...prev, ...(patch ?? {}), saving: false, notice: notice ?? null }));
        return result;
      } catch (err) {
        set((prev) => ({ ...prev, saving: false, error: err }));
        return fallback;
      }
    };

    return {
      loading: false,
      saving: false,
      error: null,
      notice: null,
      clearFeedback: () => set((prev) => ({ ...prev, error: null, notice: null })),
      ...build({ set, get, runLoad, runSave }),
    };
  });
}
