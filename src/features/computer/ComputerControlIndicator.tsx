import { useCallback, useEffect, useState } from "react";
import { Monitor, Square } from "lucide-react";
import type { ComputerControlPayload } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logError } from "@/core/log";
import { ipc } from "@/core/transport";
import { Button } from "@/ui/primitives";
import {
  applyComputerControlEvent,
  IDLE_COMPUTER_CONTROL,
  STOP_SHORTCUT_LABEL,
} from "@/features/computer/computerControlState";

export interface ComputerControlBannerProps {
  current: ComputerControlPayload;
  stopping: boolean;
  /** The raw failure of the last stop request, shown through `describeAppError`. */
  error: unknown;
  onStop: () => void;
}

/** The visible mark that noexp is operating a desktop app, with its stop control. */
export function ComputerControlBanner({ current, stopping, error, onStop }: ComputerControlBannerProps) {
  const { t } = useI18n();
  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="computer-control-indicator"
      className="fixed top-2 left-1/2 -translate-x-1/2 z-50 flex items-center gap-2 rounded-[8px] border border-accent-warm bg-elevated px-3 py-1.5 text-xs text-ink-primary shadow-lg"
    >
      <Monitor className="h-3.5 w-3.5 text-accent-warm motion-safe:animate-pulse" aria-hidden />
      <span>
        {current.app
          ? t("computer.controlActiveApp", { app: current.app, action: current.action })
          : t("computer.controlActive", { action: current.action })}
      </span>
      <Button size="sm" variant="danger" disabled={stopping} onClick={onStop}>
        <Square className="h-3 w-3" aria-hidden />
        {t("computer.controlStop")}
      </Button>
      <span className="text-ink-secondary">{t("computer.controlStopShortcut", { keys: STOP_SHORTCUT_LABEL })}</span>
      {error != null && <span className="text-accent-rose">{describeErrorSummary(error, t)}</span>}
    </div>
  );
}

/** Listens for desktop operations and shows the banner while any is in flight. */
export function ComputerControlIndicator() {
  const [state, setState] = useState(IDLE_COMPUTER_CONTROL);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void ipc
      .listen("computer:control", (event) => {
        if (!disposed) setState((prev) => applyComputerControlEvent(prev, event));
      })
      .then(
        (stop) => {
          if (disposed) stop();
          else unlisten = stop;
        },
        (reason: unknown) => logError("computer", "control_listen_failed", reason),
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (state.current === null) {
      setStopping(false);
      setError(null);
    }
  }, [state.current]);

  const stop = useCallback(async () => {
    setStopping(true);
    setError(null);
    try {
      await ipc.stopComputerControl();
    } catch (err) {
      logError("computer", "control_stop_failed", err);
      setError(err);
      setStopping(false);
    }
  }, []);

  if (state.current === null) return null;
  return (
    <ComputerControlBanner current={state.current} stopping={stopping} error={error} onStop={() => void stop()} />
  );
}
