/**
 * Single Source of Truth (M12 #6):
 * Sole owner of managed local terminal execution history, live stdout/stderr
 * stream entries, and expanded stored-output viewers (`entries`, `expandedOutputs`).
 */
import { create } from "zustand";
import type {
  BackgroundTaskInfo,
  TerminalExecResult,
  TerminalStreamChunkPayload,
} from "@/core/bindings";
import { parseRoutedTaskId } from "@/core/backgroundTaskId";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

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
  startedAt: string;
  /** Set when the command ran on an SSH host through the guarded SSH command path. */
  remoteProfileId?: string;
}

export interface ExpandedOutputState {
  open: boolean;
  loading: boolean;
  content: string | null;
  error: string | null;
}

export interface RunTerminalCommandInput {
  conversationId?: string | null;
  cwd?: string | null;
  command: string;
  timeoutSecs?: number | null;
  /** Runs on this SSH host (in its remote folder) instead of the local folder. */
  remoteProfileId?: string | null;
}

/** First 60 characters of a command, as the background task title of an SSH command carries it. */
function sshTaskTitleTail(command: string): string {
  return `: ${Array.from(command.trim()).slice(0, 60).join("")}`;
}

let execCounter = 0;

/**
 * Pre-generates a unique execId client-side BEFORE calling `ipc.executeTerminalCommand`,
 * so live `terminal:stream_chunk` events attach immediately and Stop (`cancelTerminalCommand`)
 * can terminate commands in <1s without waiting for a server round-trip id.
 */
export function generateTerminalExecId(): string {
  if (
    typeof crypto !== "undefined" &&
    typeof crypto.randomUUID === "function"
  ) {
    return `term-${crypto.randomUUID()}`;
  }
  execCounter += 1;
  return `term-${Date.now().toString(36)}-${execCounter}`;
}

/**
 * Pure reducer that appends a live stdout/stderr stream chunk to the matching terminal entry.
 */
export function appendTerminalChunk(
  entries: TerminalEntry[],
  payload: TerminalStreamChunkPayload,
): TerminalEntry[] {
  const isStderr = payload.stream === "stderr";
  const idx = entries.findIndex((entry) => entry.execId === payload.execId);
  if (idx === -1) {
    return [
      ...entries,
      {
        execId: payload.execId,
        conversationId: payload.conversationId ?? null,
        cwd: "",
        command: "",
        stdout: isStderr ? "" : payload.chunk,
        stderr: isStderr ? payload.chunk : "",
        status: "running",
        exitCode: null,
        durationMs: null,
        storedOutputId: null,
        errorMessage: null,
        startedAt: new Date().toISOString(),
      },
    ];
  }

  return entries.map((entry, i) => {
    if (i !== idx) return entry;
    return isStderr
      ? { ...entry, stderr: entry.stderr + payload.chunk }
      : { ...entry, stdout: entry.stdout + payload.chunk };
  });
}

/**
 * Pure reducer that reconciles final `TerminalExecResult` with any already-streamed chunks.
 */
export function applyTerminalResult(
  entries: TerminalEntry[],
  execId: string,
  result: TerminalExecResult,
  wasCancelled: boolean,
): TerminalEntry[] {
  const idx = entries.findIndex(
    (entry) => entry.execId === execId || entry.execId === result.execId,
  );
  const nextStatus: TerminalEntryStatus = wasCancelled ? "cancelled" : "done";

  if (idx === -1) {
    return [
      ...entries,
      {
        execId: result.execId,
        conversationId: null,
        cwd: result.cwd,
        command: result.command,
        stdout: result.stdout,
        stderr: result.stderr,
        status: nextStatus,
        exitCode: result.exitCode,
        durationMs: result.durationMs,
        storedOutputId: result.storedOutputId ?? null,
        errorMessage: null,
        startedAt: new Date().toISOString(),
      },
    ];
  }

  return entries.map((entry, i) => {
    if (i !== idx) return entry;
    return {
      ...entry,
      manualControl: undefined,
      execId: result.execId,
      cwd: result.cwd || entry.cwd,
      command: result.command || entry.command,
      stdout: result.stdout.length > 0 ? result.stdout : entry.stdout,
      stderr: result.stderr.length > 0 ? result.stderr : entry.stderr,
      status: nextStatus,
      exitCode: result.exitCode,
      durationMs: result.durationMs,
      storedOutputId: result.storedOutputId ?? null,
      errorMessage: null,
    };
  });
}

/**
 * Reconciles `background:task_updated` events emitted by agent `workspace_terminal_exec`
 * runs (`taskId = "term:<execId>"`) so TerminalPane displays the real command title,
 * final status, exit code, and duration instead of staying stuck on "Running" with a raw uuid.
 */
export function applyBackgroundTerminalTask(
  entries: TerminalEntry[],
  task: BackgroundTaskInfo,
): TerminalEntry[] {
  const routed = parseRoutedTaskId(task.taskId);
  if (task.kind !== "terminal" || routed?.kind !== "terminal") {
    return entries;
  }
  const execId = routed.ownerId;

  const parsedCommand = task.title.replace(/^\$\s*/, "").trim();
  const exitMatch = task.logSummary.match(/exit[=\s]+(-?\d+)/i);
  const durationMatch = task.logSummary.match(/(?:^|[\s(])(\d+)\s*ms\b/i);
  const parsedExit = exitMatch ? Number(exitMatch[1]) : null;
  const parsedDuration = durationMatch ? Number(durationMatch[1]) : null;

  const nextStatus: TerminalEntryStatus =
    task.status === "completed"
      ? "done"
      : task.status === "cancelled"
        ? "cancelled"
        : task.status === "failed"
          ? "error"
          : "running";

  const idx = entries.findIndex((entry) => entry.execId === execId);
  if (idx === -1) {
    return [
      ...entries,
      {
        execId,
        conversationId: task.conversationId ?? null,
        cwd: "",
        command: parsedCommand,
        stdout: "",
        stderr: "",
        status: nextStatus,
        exitCode: parsedExit ?? (nextStatus === "done" ? 0 : null),
        durationMs: parsedDuration,
        storedOutputId: null,
        errorMessage:
          nextStatus === "error" && !exitMatch && task.logSummary.trim()
            ? task.logSummary.trim()
            : null,
        startedAt: task.startedAt || new Date().toISOString(),
      },
    ];
  }

  return entries.map((entry, i) => {
    if (i !== idx) return entry;
    // Never downgrade an entry that already has full TerminalExecResult details from direct exec
    if (entry.status !== "running" && nextStatus === "running") {
      return entry;
    }
    return {
      ...entry,
      conversationId: entry.conversationId ?? task.conversationId ?? null,
      command: entry.command || parsedCommand,
      status: nextStatus,
      exitCode:
        entry.exitCode ?? parsedExit ?? (nextStatus === "done" ? 0 : null),
      durationMs: entry.durationMs ?? parsedDuration,
      errorMessage:
        entry.errorMessage ??
        (nextStatus === "error" && !exitMatch && task.logSummary.trim()
          ? task.logSummary.trim()
          : null),
    };
  });
}

/**
 * Filters terminal entries to the active conversation so switching conversations
 * never leaks command history across threads.
 */
export function selectConversationTerminalEntries(
  entries: readonly TerminalEntry[],
  conversationId: string | null | undefined,
): TerminalEntry[] {
  if (!conversationId) return entries.filter((entry) => entry.conversationId === null);
  return entries.filter(
    (entry) => !entry.conversationId || entry.conversationId === conversationId,
  );
}

interface TerminalStoreState {
  entries: TerminalEntry[];
  streamError: string | null;
  expandedOutputs: Record<string, ExpandedOutputState>;

  runCommand: (input: RunTerminalCommandInput) => Promise<TerminalExecResult | null>;
  cancelActive: (execId: string) => Promise<boolean>;
  toggleFullOutput: (execId: string, refId: string) => Promise<void>;
  clearEntries: (conversationId?: string | null) => void;
  subscribeStream: () => Promise<() => void>;
}

export const useTerminalStore = create<TerminalStoreState>((set, get) => {
  const updateEntry = (execId: string, change: (entry: TerminalEntry) => TerminalEntry) =>
    set((state) => ({ entries: state.entries.map((entry) => entry.execId === execId ? change(entry) : entry) }));
  return {
  entries: [],
  streamError: null,
  expandedOutputs: {},

  async runCommand(input) {
    const trimmed = input.command.trim();
    if (!trimmed) return null;
    const conversationId = input.conversationId ?? null;
    if (get().entries.some((entry) => entry.conversationId === conversationId && entry.manualControl)) return null;

    const execId = generateTerminalExecId();
    const entry: TerminalEntry = {
      execId,
      conversationId,
      cwd: input.cwd ?? "",
      command: trimmed,
      stdout: "",
      stderr: "",
      status: "running",
      manualControl: "running",
      exitCode: null,
      durationMs: null,
      storedOutputId: null,
      errorMessage: null,
      startedAt: new Date().toISOString(),
      ...(input.remoteProfileId ? { remoteProfileId: input.remoteProfileId } : {}),
    };

    set((state) => ({ entries: [...state.entries, entry] }));

    try {
      const result: TerminalExecResult = input.remoteProfileId
        ? await ipc.executeSshCommand({ conversationId, profileId: input.remoteProfileId, command: trimmed }).then((remote) => ({
          execId, cwd: input.cwd ?? "", command: remote.command, exitCode: remote.exitCode, stdout: remote.stdout,
          stderr: remote.stderr, storedOutputId: remote.storedOutputId, durationMs: remote.durationMs,
        }))
        : await ipc.executeTerminalCommand({
          execId,
          conversationId,
          cwd: input.cwd ?? null,
          command: trimmed,
          timeoutSecs: input.timeoutSecs ?? null,
        });
      const wasCancelled = get().entries.find((entry) => entry.execId === execId)?.manualControl === "cancelling";
      set((state) => ({ entries: applyTerminalResult(state.entries, execId, result, wasCancelled) }));
      return result;
    } catch (err) {
      updateEntry(execId, (entry) => ({
        ...entry,
        status: entry.manualControl === "cancelling" ? "cancelled" : "error",
        // A stopped SSH command says whether the remote process is gone or may still run: keep that.
        errorMessage: entry.manualControl === "cancelling" && !entry.remoteProfileId ? null : extractErrorMessage(err),
        manualControl: undefined,
      }));
      return null;
    }
  },

  async cancelActive(execId) {
    const active = get().entries.find((entry) => entry.execId === execId);
    if (active?.manualControl !== "running") return false;
    updateEntry(execId, (entry) => ({ ...entry, manualControl: "cancelling", errorMessage: null }));
    try {
      if (active.remoteProfileId) {
        const tail = sshTaskTitleTail(active.command);
        const task = (await ipc.listBackgroundTasks()).find((item) => item.kind === "ssh" && item.status === "running"
          && (item.conversationId ?? null) === active.conversationId && item.title.endsWith(tail));
        if (!task) throw new Error(`No running SSH task found for: ${active.command}`);
        if (await ipc.cancelBackgroundTask(task.taskId)) return true;
      } else if (await ipc.cancelTerminalCommand(execId)) return true;
    } catch (err) {
      updateEntry(execId, (entry) => ({ ...entry, errorMessage: extractErrorMessage(err) }));
    }
    updateEntry(execId, (entry) => entry.manualControl === "cancelling" ? { ...entry, manualControl: "running" } : entry);
    return false;
  },

  async toggleFullOutput(execId, refId) {
    const existing = get().expandedOutputs[execId];
    if (existing?.open) {
      set((state) => ({
        expandedOutputs: {
          ...state.expandedOutputs,
          [execId]: { ...existing, open: false },
        },
      }));
      return;
    }

    if (existing?.content !== null && existing?.content !== undefined) {
      set((state) => ({
        expandedOutputs: {
          ...state.expandedOutputs,
          [execId]: { ...existing, open: true, error: null },
        },
      }));
      return;
    }

    set((state) => ({
      expandedOutputs: {
        ...state.expandedOutputs,
        [execId]: { open: true, loading: true, content: null, error: null },
      },
    }));

    try {
      const entry = get().entries.find((item) => item.execId === execId);
      const stored = await ipc.fetchStoredOutput(
        refId,
        entry?.conversationId ?? null,
      );
      set((state) => ({
        expandedOutputs: {
          ...state.expandedOutputs,
          [execId]: {
            open: true,
            loading: false,
            content: stored.content,
            error: null,
          },
        },
      }));
    } catch (err) {
      set((state) => ({
        expandedOutputs: {
          ...state.expandedOutputs,
          [execId]: {
            open: true,
            loading: false,
            content: null,
            error: extractErrorMessage(err),
          },
        },
      }));
    }
  },

  clearEntries(conversationId?: string | null) {
    set((state) => {
      const current = conversationId ?? null;
      const remaining = state.entries.filter((entry) =>
        entry.conversationId !== current || entry.status === "running" || entry.manualControl,
      );
      const remainingIds = new Set(remaining.map((entry) => entry.execId));
      const nextExpanded: Record<string, ExpandedOutputState> = {};
      for (const [execId, value] of Object.entries(state.expandedOutputs)) {
        if (remainingIds.has(execId)) {
          nextExpanded[execId] = value;
        }
      }
      return {
        entries: remaining,
        expandedOutputs: nextExpanded,
      };
    });
  },

  async subscribeStream() {
    try {
      const unlistenChunk = await ipc.listen("terminal:stream_chunk", (payload) => {
        set((state) => ({
          entries: appendTerminalChunk(state.entries, payload),
        }));
      });
      const unlistenTask = await ipc.listen("background:task_updated", (payload) => {
        if (payload.kind !== "terminal") return;
        set((state) => ({
          entries: applyBackgroundTerminalTask(state.entries, payload),
        }));
      });
      return () => {
        unlistenChunk();
        unlistenTask();
      };
    } catch (err) {
      set({ streamError: extractErrorMessage(err) });
      return () => {};
    }
  },
};
});
