/**
 * Single Source of Truth (M12 #6):
 * Sole owner of scheduled jobs, per-job run history, and job mutation state
 * (`jobs`, `runsByJob`, `runningJobId`). Drawer visibility is owned by
 * `useLayoutStore`.
 */
import { create } from "zustand";
import type {
  AgentRoleInfo,
  ScheduleJob,
  ScheduleRunRecord,
} from "@/core/bindings";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";

interface SchedulesStoreState {
  jobs: ScheduleJob[];
  customRoles: AgentRoleInfo[];
  runsByJob: Record<string, ScheduleRunRecord[]>;
  loading: boolean;
  saving: boolean;
  runningJobId: string | null;
  /** The raw failure, shown through `describeAppError`; null when there is none. */
  error: unknown;
  notice: string | null;

  clearFeedback: () => void;
  refresh: () => Promise<void>;
  saveJob: (job: ScheduleJob) => Promise<ScheduleJob | null>;
  deleteJob: (jobId: string) => Promise<boolean>;
  toggleJob: (jobId: string, enabled: boolean) => Promise<void>;
  /** Runs the job now; `input` is added to this run's message only (CREAO-10). */
  runNow: (jobId: string, input?: string) => Promise<ScheduleRunRecord | null>;
  loadRuns: (jobId: string) => Promise<void>;
  /**
   * Restores a kept version as the job's new current configuration (CREAO-16). Resolves with the
   * restored job; a refusal is thrown to the caller, which shows it next to the versions.
   */
  restoreVersion: (jobId: string, revision: number, expectedRevision: number) => Promise<ScheduleJob>;
}

export const useSchedulesStore = create<SchedulesStoreState>((set, get) => ({
  jobs: [],
  customRoles: [],
  runsByJob: {},
  loading: false,
  saving: false,
  runningJobId: null,
  error: null,
  notice: null,

  clearFeedback: () => set({ error: null, notice: null }),

  refresh: async () => {
    set({ loading: true, error: null });
    try {
      const [jobs, , customRoles] = await Promise.all([
        ipc.listScheduleJobs(),
        useSkillsCatalog.getState().refresh(),
        ipc.listAgentRoles(),
      ]);
      set({ jobs, customRoles, loading: false });
    } catch (err) {
      set({ error: err, loading: false });
    }
  },

  saveJob: async (job) => {
    set({ saving: true, error: null, notice: null });
    try {
      const saved = await ipc.saveScheduleJob({
        ...job,
        updatedAt: new Date().toISOString(),
      });
      set((state) => ({
        saving: false,
        notice: "saved",
        jobs: [saved, ...state.jobs.filter((j) => j.id !== saved.id)],
      }));
      return saved;
    } catch (err) {
      set({ saving: false, error: err });
      return null;
    }
  },

  deleteJob: async (jobId) => {
    set({ saving: true, error: null, notice: null });
    try {
      const ok = await ipc.deleteScheduleJob(jobId);
      set((state) => ({
        saving: false,
        jobs: ok ? state.jobs.filter((j) => j.id !== jobId) : state.jobs,
      }));
      return ok;
    } catch (err) {
      set({ saving: false, error: err });
      return false;
    }
  },

  toggleJob: async (jobId, enabled) => {
    set({ error: null });
    try {
      const updated = await ipc.toggleScheduleJob(jobId, enabled);
      set((state) => ({
        jobs: state.jobs.map((j) => (j.id === updated.id ? updated : j)),
      }));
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
    set((state) => ({
      jobs: [restored, ...state.jobs.filter((j) => j.id !== restored.id)],
    }));
    return restored;
  },

  loadRuns: async (jobId) => {
    try {
      const runs = await ipc.listScheduleRuns({ jobId, limit: 20 });
      set((state) => ({
        runsByJob: { ...state.runsByJob, [jobId]: runs },
      }));
    } catch (err) {
      set({ error: err });
    }
  },
}));
