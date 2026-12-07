/**
 * 职责：系统技能包只读目录、开关偏好与按需 `SKILL.md` 详情的单一前端状态源。
 * 边界与依赖：归属 `src/core/`，仅依赖 `zustand`、`@/core/bindings`、`@/core/log` 与 `@/core/transport`。
 * 核心不变量/约束：请求序号 `catalogEpoch` 仅裁决最新状态写入，在途计数 `inFlightLoads`/`inFlightSaves` 在 `finally` 无条件归零防死锁；目录版本变化或非就绪状态时清空 `contentById`；内容错误按 `contentErrorId` 隔离绝不串项。
 */
import { create } from "zustand";
import type {
  SystemSkillContent,
  SystemSkillPrefOp,
  SystemSkillsCatalog,
  SystemSkillSummary,
} from "@/core/bindings";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

interface SystemSkillsCatalogState {
  catalog: SystemSkillsCatalog | null;
  loading: boolean;
  saving: boolean;
  error: unknown;
  contentById: Record<string, SystemSkillContent>;
  contentLoadingId: string | null;
  contentErrorId: string | null;
  contentError: unknown;
  refresh: () => Promise<SystemSkillsCatalog | null>;
  ensureLoaded: () => Promise<SystemSkillsCatalog | null>;
  loadContent: (skillId: string) => Promise<SystemSkillContent | null>;
  applyPrefOp: (op: SystemSkillPrefOp) => Promise<SystemSkillsCatalog | null>;
}

let inFlightLoad: Promise<SystemSkillsCatalog | null> | null = null;
let inFlightLoads = 0;
let inFlightSaves = 0;
const inFlightContent = new Map<string, Promise<SystemSkillContent | null>>();
let catalogEpoch = 0;
let contentEpoch = 0;

export function selectEnabledSystemSkills(catalog: SystemSkillsCatalog | null): SystemSkillSummary[] {
  if (!catalog || catalog.status.kind !== "ready" || !catalog.preferences.packEnabled) return [];
  return catalog.skills.filter((skill) => skill.enabled);
}

function shouldInvalidateContent(prev: SystemSkillsCatalog | null, next: SystemSkillsCatalog): boolean {
  return next.version !== prev?.version || next.status.kind !== "ready";
}

export const useSystemSkillsCatalog = create<SystemSkillsCatalogState>((set, get) => ({
  catalog: null,
  loading: false,
  saving: false,
  error: null,
  contentById: {},
  contentLoadingId: null,
  contentErrorId: null,
  contentError: null,

  refresh: async () => {
    const epoch = ++catalogEpoch;
    inFlightLoads += 1;
    set({ loading: true, error: null });
    let nextCatalog: SystemSkillsCatalog | null = null;
    let nextError: unknown = null;
    let failed = false;
    try {
      nextCatalog = await ipc.listSystemSkills();
    } catch (err) {
      failed = true;
      nextError = err;
      logWarn("system_skills", "list_failed", err);
    } finally {
      inFlightLoads = Math.max(0, inFlightLoads - 1);
      const loading = inFlightLoads > 0;
      if (epoch !== catalogEpoch) {
        set({ loading });
      } else if (failed) {
        set({ loading, error: nextError });
      } else if (nextCatalog !== null) {
        const prev = get().catalog;
        const invalidate = shouldInvalidateContent(prev, nextCatalog);
        if (invalidate && (prev !== null || nextCatalog.status.kind !== "ready")) {
          contentEpoch += 1;
          inFlightContent.clear();
        }
        set({
          catalog: nextCatalog,
          loading,
          error: null,
          ...(invalidate ? { contentById: {}, contentErrorId: null, contentError: null } : {}),
        });
      } else {
        set({ loading });
      }
    }
    if (failed) return null;
    return epoch === catalogEpoch ? nextCatalog : get().catalog;
  },

  ensureLoaded: () => {
    const state = get();
    if (state.catalog !== null) return Promise.resolve(state.catalog);
    if (inFlightLoad) return inFlightLoad;
    inFlightLoad = get().refresh().finally(() => {
      inFlightLoad = null;
    });
    return inFlightLoad;
  },

  loadContent: (skillId: string) => {
    const state = get();
    const cached = state.contentById[skillId];
    if (cached) {
      if (state.contentLoadingId !== null || state.contentError !== null || state.contentErrorId !== null) {
        set({ contentLoadingId: null, contentErrorId: null, contentError: null });
      }
      return Promise.resolve(cached);
    }
    const existing = inFlightContent.get(skillId);
    if (existing) {
      set({ contentLoadingId: skillId, contentErrorId: null, contentError: null });
      return existing;
    }
    const reqEpoch = contentEpoch;
    set({ contentLoadingId: skillId, contentErrorId: null, contentError: null });
    const req = ipc.getSystemSkillContent(skillId)
      .then((content) => {
        set((cur) => ({
          contentById: reqEpoch === contentEpoch ? { ...cur.contentById, [skillId]: content } : cur.contentById,
          contentLoadingId: cur.contentLoadingId === skillId ? null : cur.contentLoadingId,
          contentErrorId: cur.contentErrorId === skillId ? null : cur.contentErrorId,
          contentError: cur.contentErrorId === skillId ? null : cur.contentError,
        }));
        return content;
      })
      .catch((err) => {
        logWarn("system_skills", "get_content_failed", err);
        set((cur) => (cur.contentLoadingId === skillId
          ? { contentLoadingId: null, contentErrorId: skillId, contentError: err }
          : {}));
        return null;
      })
      .finally(() => {
        if (inFlightContent.get(skillId) === req) inFlightContent.delete(skillId);
      });
    inFlightContent.set(skillId, req);
    return req;
  },

  applyPrefOp: async (op: SystemSkillPrefOp) => {
    const epoch = ++catalogEpoch;
    inFlightSaves += 1;
    set({ saving: true, error: null });
    let updated: SystemSkillsCatalog | null = null;
    let nextError: unknown = null;
    let failed = false;
    try {
      updated = await ipc.updateSystemSkillState(op);
    } catch (err) {
      failed = true;
      nextError = err;
      logWarn("system_skills", "update_state_failed", err);
    } finally {
      inFlightSaves = Math.max(0, inFlightSaves - 1);
      const saving = inFlightSaves > 0;
      if (epoch !== catalogEpoch) {
        set({ saving });
      } else if (failed) {
        set({ saving, error: nextError });
      } else if (updated !== null) {
        const prev = get().catalog;
        const invalidate = shouldInvalidateContent(prev, updated);
        if (invalidate && (prev !== null || updated.status.kind !== "ready")) {
          contentEpoch += 1;
          inFlightContent.clear();
        }
        set({
          catalog: updated,
          saving,
          error: null,
          ...(invalidate ? { contentById: {}, contentErrorId: null, contentError: null } : {}),
        });
      } else {
        set({ saving });
      }
    }
    if (failed) return null;
    return epoch === catalogEpoch ? updated : get().catalog;
  },
}));
