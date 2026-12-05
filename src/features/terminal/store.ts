/**
 * 职责：唯一持有受管本地/远端终端执行历史、流式输出块与展开全量输出状态。
 * 边界与依赖：归属 `features/terminal`；仅依赖 `zustand`、`@/core/*`。
 * 核心不变量：客户端预生成 `execId` 保障流式块即时归属与秒级中断；严禁跨会话泄漏命令记录或将已完成条目回退为运行中。
 */
import { create } from "zustand";
import type { BackgroundTaskInfo, TerminalExecResult, TerminalStreamChunkPayload, TerminalSize } from "@/core/bindings";
import { parseRoutedTaskId } from "@/core/backgroundTaskId";
import { ipc } from "@/core/transport";
import { logWarn } from "@/core/log";
import { randomUuid } from "@/core/randomId";

export type TerminalEntryStatus = "running" | "done" | "cancelled" | "error";

export interface TerminalEntry {
  execId: string;
  conversationId: string | null;
  cwd: string;
  command: string;
  stdout: string;
  stderr: string;
  status: TerminalEntryStatus;
  manualControl?: "running" | "cancelling";
  exitCode: number | null;
  durationMs: number | null;
  storedOutputId: string | null;
  errorMessage: string | null;
  failure?: unknown;
  startedAt: string;
  remoteProfileId?: string;
  stopFoundNothing?: boolean;
}

export interface ExpandedOutputState {
  open: boolean;
  loading: boolean;
  content: string | null;
  error: unknown;
}

export interface RunTerminalCommandInput {
  execId?: string;
  size?: TerminalSize;
  conversationId?: string | null;
  cwd?: string | null;
  command: string;
  timeoutSecs?: number | null;
  remoteProfileId?: string | null;
}

export const generateTerminalExecId = (): string => `term-${randomUuid()}`;

function baseEntry(execId: string, conversationId: string | null, status: TerminalEntryStatus): TerminalEntry {
  return {
    execId, conversationId, cwd: "", command: "", stdout: "", stderr: "", status,
    exitCode: null, durationMs: null, storedOutputId: null, errorMessage: null, startedAt: new Date().toISOString(),
  };
}

export function appendTerminalChunk(entries: TerminalEntry[], payload: TerminalStreamChunkPayload): TerminalEntry[] {
  const isStderr = payload.stream === "stderr";
  const idx = entries.findIndex((e) => e.execId === payload.execId);
  if (idx === -1) {
    return [...entries, {
      ...baseEntry(payload.execId, payload.conversationId ?? null, "running"),
      stdout: isStderr ? "" : payload.chunk,
      stderr: isStderr ? payload.chunk : "",
    }];
  }
  return entries.map((entry, i) =>
    i !== idx ? entry : isStderr ? { ...entry, stderr: entry.stderr + payload.chunk } : { ...entry, stdout: entry.stdout + payload.chunk },
  );
}

export function applyTerminalResult(
  entries: TerminalEntry[], execId: string, result: TerminalExecResult, wasCancelled: boolean,
): TerminalEntry[] {
  const idx = entries.findIndex((e) => e.execId === execId || e.execId === result.execId);
  const status: TerminalEntryStatus = wasCancelled ? "cancelled" : "done";
  if (idx === -1) {
    return [...entries, {
      ...baseEntry(result.execId, null, status),
      cwd: result.cwd, command: result.command, stdout: result.stdout, stderr: result.stderr,
      exitCode: result.exitCode, durationMs: result.durationMs, storedOutputId: result.storedOutputId ?? null,
    }];
  }
  return entries.map((entry, i) => i !== idx ? entry : {
    ...entry, manualControl: undefined, execId: result.execId,
    cwd: result.cwd || entry.cwd, command: result.command || entry.command,
    stdout: result.stdout.length > 0 ? result.stdout : entry.stdout,
    stderr: result.stderr.length > 0 ? result.stderr : entry.stderr,
    status, exitCode: result.exitCode, durationMs: result.durationMs,
    storedOutputId: result.storedOutputId ?? null, errorMessage: null,
  });
}

export function applyBackgroundTerminalTask(entries: TerminalEntry[], task: BackgroundTaskInfo): TerminalEntry[] {
  const routed = parseRoutedTaskId(task.taskId);
  if (task.kind !== "terminal" || routed?.kind !== "terminal") return entries;
  const execId = routed.ownerId;
  const parsedCommand = task.title.replace(/^\$\s*/, "").trim();
  const exitMatch = task.logSummary.match(/exit[=\s]+(-?\d+)/i);
  const durationMatch = task.logSummary.match(/(?:^|[\s(])(\d+)\s*ms\b/i);
  const parsedExit = exitMatch ? Number(exitMatch[1]) : null;
  const parsedDuration = durationMatch ? Number(durationMatch[1]) : null;
  const nextStatus: TerminalEntryStatus = task.status === "completed" ? "done"
    : task.status === "cancelled" ? "cancelled" : task.status === "failed" ? "error" : "running";
  const errSummary = nextStatus === "error" && !exitMatch && task.logSummary.trim() ? task.logSummary.trim() : null;

  const idx = entries.findIndex((e) => e.execId === execId);
  if (idx === -1) {
    return [...entries, {
      ...baseEntry(execId, task.conversationId ?? null, nextStatus),
      command: parsedCommand,
      exitCode: parsedExit ?? (nextStatus === "done" ? 0 : null),
      durationMs: parsedDuration,
      errorMessage: errSummary,
      startedAt: task.startedAt || new Date().toISOString(),
    }];
  }
  return entries.map((entry, i) => {
    if (i !== idx || (entry.status !== "running" && nextStatus === "running")) return entry;
    return {
      ...entry,
      conversationId: entry.conversationId ?? task.conversationId ?? null,
      command: entry.command || parsedCommand,
      status: nextStatus,
      exitCode: entry.exitCode ?? parsedExit ?? (nextStatus === "done" ? 0 : null),
      durationMs: entry.durationMs ?? parsedDuration,
      errorMessage: entry.errorMessage ?? errSummary,
    };
  });
}

export function selectConversationTerminalEntries(
  entries: readonly TerminalEntry[], conversationId: string | null | undefined,
): TerminalEntry[] {
  return conversationId
    ? entries.filter((e) => !e.conversationId || e.conversationId === conversationId)
    : entries.filter((e) => e.conversationId === null);
}

interface TerminalStoreState {
  entries: TerminalEntry[];
  streamError: unknown;
  expandedOutputs: Record<string, ExpandedOutputState>;
  runCommand: (input: RunTerminalCommandInput) => Promise<TerminalExecResult | null>;
  cancelActive: (execId: string) => Promise<boolean>;
  toggleFullOutput: (execId: string, refId: string) => Promise<void>;
  clearEntries: (conversationId?: string | null) => void;
  subscribeStream: () => Promise<() => void>;
}

export const useTerminalStore = create<TerminalStoreState>((set, get) => {
  const updateEntry = (execId: string, change: (entry: TerminalEntry) => TerminalEntry) =>
    set((s) => ({ entries: s.entries.map((e) => (e.execId === execId ? change(e) : e)) }));
  const setExpanded = (execId: string, state: ExpandedOutputState) =>
    set((s) => ({ expandedOutputs: { ...s.expandedOutputs, [execId]: state } }));

  return {
    entries: [],
    streamError: null,
    expandedOutputs: {},

    async runCommand(input) {
      const trimmed = input.command.trim();
      const conversationId = input.conversationId ?? null;
      if (!trimmed || get().entries.some((e) => e.conversationId === conversationId && e.manualControl)) return null;

      const execId = input.execId ?? generateTerminalExecId();
      set((s) => ({
        entries: [...s.entries, {
          ...baseEntry(execId, conversationId, "running"),
          cwd: input.cwd ?? "", command: trimmed, manualControl: "running",
          ...(input.remoteProfileId ? { remoteProfileId: input.remoteProfileId } : {}),
        }],
      }));

      try {
        const result: TerminalExecResult = input.remoteProfileId
          ? await ipc.executeSshCommand({ conversationId, profileId: input.remoteProfileId, command: trimmed, execId }).then((r) => ({
            execId, cwd: input.cwd ?? "", command: r.command, exitCode: r.exitCode,
            stdout: r.stdout, stderr: r.stderr, storedOutputId: r.storedOutputId, durationMs: r.durationMs,
          }))
          : input.size
            ? await ipc.executeInteractiveTerminal({ req: { execId, conversationId, cwd: input.cwd ?? null, command: trimmed, timeoutSecs: input.timeoutSecs ?? null }, size: input.size })
            : await ipc.executeTerminalCommand({ execId, conversationId, cwd: input.cwd ?? null, command: trimmed, timeoutSecs: input.timeoutSecs ?? null });
        const wasCancelled = get().entries.find((e) => e.execId === execId)?.manualControl === "cancelling";
        set((s) => ({ entries: applyTerminalResult(s.entries, execId, result, wasCancelled) }));
        return result;
      } catch (err) {
        updateEntry(execId, (e) => ({
          ...e,
          status: e.manualControl === "cancelling" ? "cancelled" : "error",
          failure: e.manualControl === "cancelling" && !e.remoteProfileId ? null : err,
          manualControl: undefined,
        }));
        return null;
      }
    },

    async cancelActive(execId) {
      if (get().entries.find((e) => e.execId === execId)?.manualControl !== "running") return false;
      updateEntry(execId, (e) => ({ ...e, manualControl: "cancelling", errorMessage: null, failure: null, stopFoundNothing: undefined }));
      try {
        if (await ipc.cancelTerminalCommand(execId)) return true;
        logWarn("terminal", "stop_found_nothing", execId);
        updateEntry(execId, (e) => ({ ...e, stopFoundNothing: true }));
      } catch (err) {
        updateEntry(execId, (e) => ({ ...e, failure: err }));
      }
      updateEntry(execId, (e) => (e.manualControl === "cancelling" ? { ...e, manualControl: "running" } : e));
      return false;
    },

    async toggleFullOutput(execId, refId) {
      const existing = get().expandedOutputs[execId];
      if (existing?.open) { setExpanded(execId, { ...existing, open: false }); return; }
      if (existing?.content != null) { setExpanded(execId, { ...existing, open: true, error: null }); return; }
      setExpanded(execId, { open: true, loading: true, content: null, error: null });
      try {
        const stored = await ipc.fetchStoredOutput(refId, get().entries.find((e) => e.execId === execId)?.conversationId ?? null);
        setExpanded(execId, { open: true, loading: false, content: stored.content, error: null });
      } catch (err) {
        setExpanded(execId, { open: true, loading: false, content: null, error: err });
      }
    },

    clearEntries(conversationId?: string | null) {
      const current = conversationId ?? null;
      set((s) => {
        const entries = s.entries.filter((e) => e.conversationId !== current || e.status === "running" || e.manualControl);
        const keep = new Set(entries.map((e) => e.execId));
        return {
          entries,
          expandedOutputs: Object.fromEntries(Object.entries(s.expandedOutputs).filter(([id]) => keep.has(id))),
        };
      });
    },

    async subscribeStream() {
      try {
        const unlistenChunk = await ipc.listen("terminal:stream_chunk", (p) => set((s) => ({ entries: appendTerminalChunk(s.entries, p) })));
        const unlistenTask = await ipc.listen("background:task_updated", (p) => {
          if (p.kind === "terminal") set((s) => ({ entries: applyBackgroundTerminalTask(s.entries, p) }));
        });
        return () => { unlistenChunk(); unlistenTask(); };
      } catch (err) {
        set({ streamError: err });
        return () => {};
      }
    },
  };
});
