import type { ClientLogEntry } from "@/core/bindings";
import { parseAppError } from "@/core/errors";
import { ipc } from "@/core/transport";

export function reportClientLog(entry: ClientLogEntry): void {
  ipc.reportClientLog(entry).catch((err) => {
    console.warn("[noexp/log] failed to forward client log:", err);
  });
}

export function logUiError(
  moduleName: string,
  event: string,
  err: unknown,
  runId?: string | null,
): void {
  const parsed = parseAppError(err);
  reportClientLog({
    level: "error",
    module: moduleName,
    event,
    message: parsed.message,
    runId: runId ?? parsed.runId,
    errorCode: parsed.code,
    detail: parsed.detail,
  });
}

let globalHandlersInstalled = false;

export function installGlobalErrorLogging(): void {
  if (globalHandlersInstalled || typeof window === "undefined") return;
  globalHandlersInstalled = true;

  window.addEventListener("error", (ev) => {
    logUiError("UI-GLOBAL", "window_error", ev.error ?? ev.message);
  });

  window.addEventListener("unhandledrejection", (ev) => {
    logUiError("UI-GLOBAL", "unhandled_rejection", ev.reason);
  });
}
