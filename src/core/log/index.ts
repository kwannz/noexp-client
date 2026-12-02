import type { ClientLogEntry } from "@/core/bindings";
import { parseAppError } from "@/core/errors";

/**
 * The single client log interface. Every production log line goes through
 * `logWarn` / `logError`: it is printed to the devtools console and forwarded
 * into the unified backend log. This is the only module allowed to touch
 * `console` directly (enforced by `scripts/check.mjs`).
 */
function reportClientLog(entry: ClientLogEntry): void {
  // Loaded lazily: the transport itself logs through this module, so a static
  // import would form an evaluation cycle (transport -> log -> transport).
  import("@/core/transport")
    .then(({ ipc }) => ipc.reportClientLog(entry))
    .catch((err) => {
      // Must not route through logWarn/logError: a failed forward would forward again.
      console.warn("[noexp/log] failed to forward client log:", err);
    });
}

type LogLevel = "warn" | "error";

function forward(
  level: LogLevel,
  moduleName: string,
  event: string,
  err: unknown,
  runId?: string | null,
): void {
  const parsed = parseAppError(err);
  reportClientLog({
    level,
    module: moduleName,
    event,
    message: parsed.message,
    runId: runId ?? parsed.runId,
    errorCode: parsed.code,
    detail: parsed.detail,
  });
}

/** Logs a recoverable problem to the console and the backend log. */
export function logWarn(
  moduleName: string,
  event: string,
  err: unknown,
  runId?: string | null,
): void {
  console.warn(`[noexp/${moduleName}] ${event}:`, err);
  forward("warn", moduleName, event, err, runId);
}

/** Logs a failure to the console and the backend log. */
export function logError(
  moduleName: string,
  event: string,
  err: unknown,
  runId?: string | null,
): void {
  console.error(`[noexp/${moduleName}] ${event}:`, err);
  forward("error", moduleName, event, err, runId);
}

let globalHandlersInstalled = false;

export function installGlobalErrorLogging(): void {
  if (globalHandlersInstalled || typeof window === "undefined") return;
  globalHandlersInstalled = true;

  // The browser already prints uncaught errors to the console; only forward them.
  window.addEventListener("error", (ev) => {
    forward("error", "UI-GLOBAL", "window_error", ev.error ?? ev.message);
  });

  window.addEventListener("unhandledrejection", (ev) => {
    forward("error", "UI-GLOBAL", "unhandled_rejection", ev.reason);
  });
}
