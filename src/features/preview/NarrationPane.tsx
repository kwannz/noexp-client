import { useEffect, useRef, useState } from "react";
import { AudioLines, Download } from "lucide-react";
import type { NarrationEngine } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { buildExportFilename, triggerBlobDownload } from "@/ui/download";
import { Button, InlineNotice } from "@/ui/primitives";
import { narrationLength, narrationScript, wavFromBase64 } from "./narration";

type EngineState =
  | { status: "checking" }
  | { status: "ready"; engine: NarrationEngine }
  | { status: "missing"; error: unknown };

interface Clip {
  blob: Blob;
  url: string;
  title: string;
}

interface NarrationPaneProps {
  /** The reply text the script starts from. */
  initial: string;
}

/**
 * CREAO-09: Preview's narration tool. The script starts from a reply, the host's speech engine renders it
 * to a WAV on this computer, and the result plays here and downloads as a file.
 */
export function NarrationPane({ initial }: NarrationPaneProps) {
  const { t } = useI18n();
  const [script, setScript] = useState(() => narrationScript(initial));
  const [engine, setEngine] = useState<EngineState>({ status: "checking" });
  const [clip, setClip] = useState<Clip | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    ipc.checkNarrationEngine().then(
      (found) => { if (mounted.current) setEngine({ status: "ready", engine: found }); },
      (err) => {
        logWarn("narration", "speech_engine_unavailable", err);
        if (mounted.current) setEngine({ status: "missing", error: err });
      },
    );
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => () => { if (clip) URL.revokeObjectURL(clip.url); }, [clip]);

  const length = narrationLength(script);
  const max = engine.status === "ready" ? engine.engine.maxChars : null;
  const tooLong = max !== null && length > max;
  const canRender = engine.status === "ready" && !busy && length > 0 && !tooLong;

  const render = async () => {
    if (!canRender) return;
    setBusy(true);
    setError(null);
    // The player only ever holds the audio of the script it was rendered from.
    setClip(null);
    try {
      const blob = wavFromBase64(await ipc.renderNarration(script));
      if (!mounted.current) return;
      const title = script.trim().split("\n")[0] ?? "";
      setClip({ blob, url: URL.createObjectURL(blob), title });
    } catch (err) {
      logWarn("narration", "render_failed", err);
      if (mounted.current) setError(err);
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col gap-3 overflow-auto p-4">
      <h2 className="text-sm font-semibold text-ink-primary">{t("narration.title")}</h2>
      <label className="grid gap-1 text-xs text-ink-secondary">
        {t("narration.script")}
        <textarea
          className="min-h-36 w-full rounded-lg border border-hairline bg-surface p-3 text-sm leading-relaxed text-ink-primary"
          value={script}
          disabled={busy}
          onChange={(event) => setScript(event.target.value)}
          aria-describedby="narration-script-help"
        />
      </label>
      <div id="narration-script-help" className="flex flex-wrap items-baseline justify-between gap-2 text-xs text-ink-muted">
        <span>
          {engine.status === "ready" ? t("narration.help", { engine: engine.engine.name })
            : engine.status === "checking" ? t("narration.checking") : t("narration.unavailable")}
        </span>
        {max !== null && (
          <span className={tooLong ? "tabular-nums text-accent-rose" : "tabular-nums"}>
            {t("narration.count", { count: length, max })}
          </span>
        )}
      </div>
      {engine.status === "missing" && <InlineNotice tone="error">{describeErrorSummary(engine.error, t)}</InlineNotice>}
      {tooLong && <InlineNotice tone="error">{t("narration.tooLong", { max: max ?? 0 })}</InlineNotice>}
      {engine.status === "ready" && length === 0 && <p className="text-xs text-ink-muted">{t("narration.empty")}</p>}
      <div>
        <Button size="xs" variant="accent" disabled={!canRender} onClick={() => void render()}>
          <AudioLines className="h-3.5 w-3.5" />{t(busy ? "narration.rendering" : "narration.render")}
        </Button>
      </div>
      {error != null && <InlineNotice tone="error">{describeErrorSummary(error, t)}</InlineNotice>}
      {clip && (
        <div className="grid gap-3 border-t border-hairline pt-3">
          <audio className="w-full" src={clip.url} controls aria-label={t("narration.audio")} />
          <div>
            <Button size="xs" variant="outline" onClick={() => triggerBlobDownload(clip.blob, buildExportFilename(clip.title, "wav", { fallback: "narration" }))}>
              <Download className="h-3.5 w-3.5" />{t("narration.download")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
