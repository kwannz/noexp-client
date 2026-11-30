import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Eye,
  Save,
  Send,
} from "lucide-react";
import type {
  TelemetryConfig,
  TelemetryMode,
  TelemetryPreview,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";

export interface TelemetrySectionProps {
  open: boolean;
}

export function TelemetrySection({ open }: TelemetrySectionProps) {
  const { t } = useI18n();
  const [config, setConfig] = useState<TelemetryConfig>({
    mode: "off",
    endpoint: "",
    updatedAt: "",
  });
  const [confirmFullLogs, setConfirmFullLogs] = useState(false);
  const [preview, setPreview] = useState<TelemetryPreview | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    void (async () => {
      try {
        const loaded = await ipc.getTelemetryConfig();
        if (!cancelled) {
          setConfig(loaded);
          setPreview(null);
          setStatusMsg(null);
          setConfirmFullLogs(false);
        }
      } catch (err) {
        if (!cancelled) {
          setStatusMsg(extractErrorMessage(err));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [open]);

  const handleSelectMode = (nextMode: TelemetryMode) => {
    setStatusMsg(null);
    if (nextMode === "full_logs" && config.mode !== "full_logs") {
      setConfirmFullLogs(true);
      return;
    }
    setConfirmFullLogs(false);
    setConfig((prev) => ({ ...prev, mode: nextMode }));
  };

  const handleConfirmFullLogs = () => {
    setConfirmFullLogs(false);
    setConfig((prev) => ({ ...prev, mode: "full_logs" }));
  };

  const handleSave = async () => {
    setBusy(true);
    setStatusMsg(null);
    try {
      const saved = await ipc.saveTelemetryConfig(config);
      setConfig(saved);
      setStatusMsg(t("telemetry.saved"));
    } catch (err) {
      setStatusMsg(extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const handlePreview = async () => {
    setBusy(true);
    setStatusMsg(null);
    try {
      const res = await ipc.previewTelemetryPayload(config.mode);
      setPreview(res);
    } catch (err) {
      setStatusMsg(extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const handleFlush = async () => {
    setBusy(true);
    setStatusMsg(null);
    try {
      await ipc.saveTelemetryConfig(config);
      const sent = await ipc.flushTelemetryNow();
      setStatusMsg(
        sent ? t("telemetry.flushedOk") : t("telemetry.flushedSkipped"),
      );
    } catch (err) {
      setStatusMsg(extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="space-y-2.5 rounded-xl bg-elevated/50 border border-hairline p-3.5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
          <Activity className="h-3.5 w-3.5 text-accent-cool" />
          {t("telemetry.title")}
        </div>
        <Badge variant={config.mode === "off" ? "neutral" : "warm"}>
          {t(`telemetry.mode.${config.mode}`)}
        </Badge>
      </div>
      <p className="text-[11px] text-ink-muted">{t("telemetry.subtitle")}</p>

      <div className="grid grid-cols-3 gap-1.5">
        {(["off", "stats", "full_logs"] as const).map((mode) => (
          <button
            key={mode}
            type="button"
            onClick={() => handleSelectMode(mode)}
            className={
              config.mode === mode
                ? "px-2 py-1.5 rounded-lg border border-accent-cool/60 bg-[var(--accent-cool-soft)] text-[11.5px] font-medium text-ink-primary"
                : "px-2 py-1.5 rounded-lg border border-hairline bg-canvas text-[11.5px] text-ink-secondary hover:text-ink-primary"
            }
          >
            {t(`telemetry.mode.${mode}`)}
          </button>
        ))}
      </div>

      {config.mode === "stats" && (
        <p className="text-[11px] text-ink-muted">
          {t("telemetry.mode.statsDesc")}
        </p>
      )}
      {config.mode === "full_logs" && (
        <p className="text-[11px] text-accent-warm">
          {t("telemetry.mode.fullLogsDesc")}
        </p>
      )}

      {confirmFullLogs && (
        <div className="rounded-lg border border-accent-warm/50 bg-[var(--accent-warm-soft)] p-2.5 space-y-2 text-[11.5px]">
          <div className="flex items-start gap-1.5 text-ink-primary font-medium">
            <AlertTriangle className="h-3.5 w-3.5 text-accent-warm shrink-0 mt-0.5" />
            <span>{t("telemetry.fullLogsConfirmTitle")}</span>
          </div>
          <p className="text-ink-secondary leading-relaxed">
            {t("telemetry.fullLogsConfirmBody")}
          </p>
          <div className="flex items-center justify-end gap-1.5">
            <Button
              size="xs"
              variant="ghost"
              onClick={() => setConfirmFullLogs(false)}
            >
              {t("common.cancel")}
            </Button>
            <Button
              size="xs"
              variant="accent"
              onClick={handleConfirmFullLogs}
            >
              {t("telemetry.fullLogsConfirmAccept")}
            </Button>
          </div>
        </div>
      )}

      <div className="space-y-1">
        <label className="text-[11px] text-ink-secondary">
          {t("telemetry.endpointLabel")}
        </label>
        <input
          value={config.endpoint}
          onChange={(e) =>
            setConfig((prev) => ({ ...prev, endpoint: e.target.value }))
          }
          placeholder={t("telemetry.endpointPlaceholder")}
          className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted"
        />
      </div>

      <div className="flex items-center gap-1.5 flex-wrap">
        <Button
          size="xs"
          variant="outline"
          disabled={busy}
          onClick={() => void handleSave()}
        >
          <Save className="h-3 w-3" />
          {t("telemetry.save")}
        </Button>
        <Button
          size="xs"
          variant="outline"
          disabled={busy}
          onClick={() => void handlePreview()}
        >
          <Eye className="h-3 w-3" />
          {t("telemetry.preview")}
        </Button>
        <Button
          size="xs"
          variant="ghost"
          disabled={busy || config.mode === "off" || !config.endpoint.trim()}
          onClick={() => void handleFlush()}
        >
          <Send className="h-3 w-3" />
          {t("telemetry.flushNow")}
        </Button>
      </div>

      {statusMsg && (
        <div className="text-[11.5px] text-ink-secondary">{statusMsg}</div>
      )}

      {preview && (
        <div className="space-y-1.5 rounded-lg border border-hairline bg-canvas p-2.5">
          <div className="flex items-center justify-between text-[11px] text-ink-secondary">
            <span>
              {t("telemetry.previewRecords", { count: preview.recordCount })}
            </span>
            <Badge variant="neutral">{preview.mode}</Badge>
          </div>
          {preview.warning && (
            <div className="text-[11px] text-accent-warm">{preview.warning}</div>
          )}
          <pre className="max-h-40 overflow-auto text-[10.5px] font-mono text-ink-secondary whitespace-pre-wrap break-all">
            {preview.payloadJson}
          </pre>
        </div>
      )}
    </section>
  );
}
