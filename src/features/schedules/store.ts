/**
 * 职责：定时任务（`jobs`）、按任务聚合的执行历史（`runsByJob`）及立即执行/版本回滚状态的唯一状态源。
 * 边界与依赖：基于 `@/core/createResourceStore`，依赖 `@/core/skillsCatalog` 与 `@/core/transport`；抽屉显隐归 `useLayoutStore`。
 * 核心不变量/约束：并发 `refresh` 受代际守卫保护；`restoreVersion` 将冲突或校验异常原样抛给 `ScheduleVersions` 局部展示。
 */
import type { AgentRoleInfo, ScheduleJob, ScheduleRunRecord } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";

interface SchedulesStoreFields {
  jobs: ScheduleJob[];
  customRoles: AgentRoleInfo[];
  runsByJob: Record<string, ScheduleRunRecord[]>;
  runningJobId: string | null;
  refresh: () => Promise<void>;
  saveJob: (job: ScheduleJob) => Promise<ScheduleJob | null>;
  deleteJob: (jobId: string) => Promise<boolean>;
  toggleJob: (jobId: string, enabled: boolean) => Promise<void>;
  runNow: (jobId: string, input?: string) => Promise<ScheduleRunRecord | null>;
  loadRuns: (jobId: string) => Promise<void>;
  restoreVersion: (jobId: string, revision: number, expectedRevision: number) => Promise<ScheduleJob>;
}

export const useSchedulesStore = createResourceStore<SchedulesStoreFields>(({ set, get, runLoad, runSave }) => ({
  jobs: [],
  customRoles: [],
  runsByJob: {},
  runningJobId: null,

  refresh: () =>
    runLoad(async () => {
      const [jobs, , customRoles] = await Promise.all([
        ipc.listScheduleJobs(),
        useSkillsCatalog.getState().refresh(),
        ipc.listAgentRoles(),
      ]);
      return { jobs, customRoles };
    }),

  saveJob: (job) =>
    runSave(async () => {
      const saved = await ipc.saveScheduleJob({ ...job, updatedAt: new Date().toISOString() });
      return {
        result: saved,
        notice: "saved",
        patch: { jobs: [saved, ...get().jobs.filter((j) => j.id !== saved.id)] },
      };
    }, null),

  deleteJob: (jobId) =>
    runSave(async () => {
      const ok = await ipc.deleteScheduleJob(jobId);
      return {
        result: ok,
        patch: ok ? { jobs: get().jobs.filter((j) => j.id !== jobId) } : undefined,
      };
    }, false),

  toggleJob: async (jobId, enabled) => {
    set({ error: null });
    try {
      const updated = await ipc.toggleScheduleJob(jobId, enabled);
      set((state) => ({ jobs: state.jobs.map((j) => (j.id === updated.id ? updated : j)) }));
    } catch (err) {
      set({ error: err });
    }
  },

  runNow: async (jobId, input) => {
    set({ runningJobId: jobId, error: null, notice: null });
    try {
      const rec = await ipc.runScheduleJobNow(jobId, input);
      await get().loadRuns(jobId);
      await get().refresh();
      set({ runningJobId: null, notice: `ran:${rec.status}` });
      return rec;
    } catch (err) {
      set({ runningJobId: null, error: err });
      return null;
    }
  },

  restoreVersion: async (jobId, revision, expectedRevision) => {
    set({ error: null, notice: null });
    const restored = await ipc.restoreScheduleVersion({ jobId, revision, expectedRevision });
    set((state) => ({ jobs: [restored, ...state.jobs.filter((j) => j.id !== restored.id)] }));
    return restored;
  },

  loadRuns: async (jobId) => {
    try {
      const runs = await ipc.listScheduleRuns({ jobId, limit: 20 });
      set((state) => ({ runsByJob: { ...state.runsByJob, [jobId]: runs } }));
    } catch (err) {
      set({ error: err });
    }
  },
}));
