import { describeAppError } from "@/core/errors";
import { useCallback, useEffect, useState } from "react";
import { Camera, Monitor, RefreshCw, ShieldCheck, TreePine } from "lucide-react";
import type {
  ComputerPermissionState,
  ComputerScreenshotResult,
  ComputerSnapshotResult,
  ComputerStatus,
  ComputerWindowInfo,
} from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";

function permissionLabelKey(state: ComputerPermissionState): TranslationKey {
  switch (state) {
    case "granted":
      return "computer.permGranted";
    case "denied":
      return "computer.permDenied";
    default:
      return "computer.permUnknown";
  }
}

export function ComputerPane({ visible }: { visible: boolean }) {
  const { t } = useI18n();
  const [status, setStatus] = useState<ComputerStatus | null>(null);
  const [windows, setWindows] = useState<ComputerWindowInfo[]>([]);
  const [selectedWin, setSelectedWin] = useState<ComputerWindowInfo | null>(null);
  const [diffMode, setDiffMode] = useState(true);
  const [snapshot, setSnapshot] = useState<ComputerSnapshotResult | null>(null);
  const [screenshot, setScreenshot] = useState<ComputerScreenshotResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const refreshAll = useCallback(async () => {
    setLoading(true);
    setErrorMsg(null);
    try {
      const st = await ipc.getComputerStatus();
      setStatus(st);
      if (st.available) {
        const list = await ipc.listComputerWindows(null);
        const visibleOnly = list.filter((w) => w.visible || w.accessible);
        setWindows(visibleOnly);
      } else {
        setWindows([]);
      }
    } catch (err) {
      setErrorMsg(describeAppError(err, t).summary);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (visible && status === null) {
      void refreshAll();
    }
  }, [visible, status, refreshAll]);

  const handleSnapshot = useCallback(
    async (win: ComputerWindowInfo) => {
      setSelectedWin(win);
      setLoading(true);
      setErrorMsg(null);
      try {
        const res = await ipc.snapshotComputer({
          app: win.appName,
          windowId: win.id,
          windowTitle: win.title,
          interactiveOnly: true,
          compact: true,
          skeleton: false,
          includeBounds: false,
          diffFromLast: diffMode,
        });
        setSnapshot(res);
      } catch (err) {
        setErrorMsg(describeAppError(err, t).summary);
      } finally {
        setLoading(false);
      }
    },
    [diffMode],
  );

  const handleScreenshot = useCallback(async (win: ComputerWindowInfo) => {
    setSelectedWin(win);
    setLoading(true);
    setErrorMsg(null);
    try {
      const res = await ipc.captureComputerScreenshot({
        app: win.appName,
        windowId: win.id,
        windowTitle: win.title,
      });
      setScreenshot(res);
    } catch (err) {
      setErrorMsg(describeAppError(err, t).summary);
    } finally {
      setLoading(false);
    }
  }, []);

  return (
    <div className="h-full w-full flex flex-col bg-surface text-ink-primary overflow-hidden">
      <div className="px-3 py-2 border-b border-hairline flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <Monitor className="h-4 w-4 text-accent-cool shrink-0" />
          <span className="text-xs font-medium truncate">
            {status?.available
              ? `agent-desktop ${status.version ?? ""}`.trim()
              : status === null && loading
                ? t("computer.tabTitle")
                : t("computer.statusUnavailable")}
          </span>
          {status !== null && (
            <Badge variant={status.available ? "emerald" : "neutral"}>
              {status.available
                ? t("computer.statusReady")
                : t("computer.statusUnavailable")}
            </Badge>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          <Badge variant="cool">
            <ShieldCheck className="h-3 w-3 mr-1" />
            {t("computer.headlessBadge")}
          </Badge>
          <Button
            variant="ghost"
            size="xs"
            onClick={() => void refreshAll()}
            disabled={loading}
          >
            <RefreshCw className={loading ? "h-3.5 w-3.5 animate-spin" : "h-3.5 w-3.5"} />
            <span className="ml-1">{t("computer.refresh")}</span>
          </Button>
        </div>
      </div>

      {status && (
        <div className="px-3 py-2 border-b border-hairline flex flex-wrap items-center gap-2 text-[11px]">
          <span>
            {t("computer.permAccessibility")}:{" "}
            <strong>{t(permissionLabelKey(status.permissions.accessibility))}</strong>
          </span>
          <span>
            {t("computer.permScreen")}:{" "}
            <strong>{t(permissionLabelKey(status.permissions.screenRecording))}</strong>
          </span>
          <span>
            {t("computer.permAutomation")}:{" "}
            <strong>{t(permissionLabelKey(status.permissions.automation))}</strong>
          </span>
          {status.detail && (
            <span className="text-ink-muted truncate">{status.detail}</span>
          )}
        </div>
      )}

      {errorMsg && (
        <div className="mx-3 mt-2 px-2.5 py-1.5 rounded border border-accent-rose/40 bg-accent-rose/10 text-xs text-accent-rose">
          {errorMsg}
        </div>
      )}

      <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-3">
        <div className="flex items-center justify-between">
          <h3 className="text-xs font-semibold text-ink-muted uppercase tracking-wider">
            {t("computer.windowsHeading")} ({windows.length})
          </h3>
          <label className="flex items-center gap-1.5 text-xs text-ink-muted cursor-pointer">
            <input
              type="checkbox"
              checked={diffMode}
              onChange={(ev) => setDiffMode(ev.target.checked)}
            />
            {t("computer.diffToggle")}
          </label>
        </div>

        {windows.length === 0 ? (
          <p className="text-xs text-ink-muted py-4 text-center">
            {t("computer.emptyWindows")}
          </p>
        ) : (
          <div className="space-y-1.5">
            {windows.slice(0, 24).map((win) => (
              <div
                key={win.id}
                className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded border border-hairline bg-elevated"
              >
                <div className="min-w-0">
                  <div className="text-xs font-medium truncate">
                    {win.appName}
                    {win.title && win.title !== win.appName ? ` — ${win.title}` : ""}
                  </div>
                  <div className="text-[11px] text-ink-muted">
                    {win.id} · PID {win.pid}
                  </div>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={loading}
                    onClick={() => void handleSnapshot(win)}
                  >
                    <TreePine className="h-3.5 w-3.5 mr-1" />
                    {t("computer.snapshotBtn")}
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={loading}
                    onClick={() => void handleScreenshot(win)}
                  >
                    <Camera className="h-3.5 w-3.5 mr-1" />
                    {t("computer.screenshotBtn")}
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}

        {snapshot && (
          <div className="rounded border border-hairline p-2.5 space-y-1.5 bg-elevated">
            <div className="flex items-center justify-between text-xs">
              <span className="font-medium">
                {snapshot.app || selectedWin?.appName} · {snapshot.snapshotId} ({snapshot.refCount} refs)
              </span>
              {snapshot.diff && (
                <Badge variant={snapshot.diff.changed ? "warm" : "emerald"}>
                  {snapshot.diff.changed
                    ? snapshot.diff.summary
                    : t("computer.diffNoChange")}
                </Badge>
              )}
            </div>
            <pre className="text-[11px] font-mono overflow-x-auto max-h-56 whitespace-pre-wrap text-ink-muted">
              {JSON.stringify(snapshot.diff ?? snapshot.tree ?? {}, null, 2)}
            </pre>
          </div>
        )}

        {screenshot && (
          <div className="rounded border border-hairline p-2 space-y-1.5 bg-elevated">
            <div className="text-xs font-medium">
              {screenshot.app ?? selectedWin?.appName} ({screenshot.width ?? "?"}×
              {screenshot.height ?? "?"})
            </div>
            <img
              src={`data:${screenshot.mimeType};base64,${screenshot.base64Png}`}
              alt={screenshot.app ?? "Desktop window"}
              className="w-full h-auto rounded border border-hairline"
            />
          </div>
        )}
      </div>
    </div>
  );
}
