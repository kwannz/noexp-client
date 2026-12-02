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
import { extractErrorMessage } from "@/core/errors";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";

interface SchedulesStoreState {
  jobs: ScheduleJob[];
  customRoles: AgentRoleInfo[];
  runsByJob: Record<string, ScheduleRunRecord[]>;
  loading: boolean;
  saving: boolean;
  runningJobId: string | null;
  error: string | null;
  notice: string | null;

  clearFeedback: () => void;
  refresh: () => Promise<void>;
  saveJob: (job: ScheduleJob) => Promise<ScheduleJob | null>;
  deleteJob: (jobId: string) => Promise<boolean>;
  toggleJob: (jobId: string, enabled: boolean) => Promise<void>;
  runNow: (jobId: string) => Promise<ScheduleRunRecord | null>;
  loadRuns: (jobId: string) => Promise<void>;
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
      set({ error: extractErrorMessage(err), loading: false });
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
      set({ saving: false, error: extractErrorMessage(err) });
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
      set({ saving: false, error: extractErrorMessage(err) });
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
      set({ error: extractErrorMessage(err) });
    }
  },

  runNow: async (jobId) => {
    set({ runningJobId: jobId, error: null, notice: null });
    try {
      const rec = await ipc.runScheduleJobNow(jobId);
      await get().loadRuns(jobId);
      await get().refresh();
      set({ runningJobId: null, notice: `ran:${rec.status}` });
      return rec;
    } catch (err) {
      set({ runningJobId: null, error: extractErrorMessage(err) });
      return null;
    }
  },

  loadRuns: async (jobId) => {
    try {
      const runs = await ipc.listScheduleRuns({ jobId, limit: 20 });
      set((state) => ({
        runsByJob: { ...state.runsByJob, [jobId]: runs },
      }));
    } catch (err) {
      set({ error: extractErrorMessage(err) });
    }
  },
}));
