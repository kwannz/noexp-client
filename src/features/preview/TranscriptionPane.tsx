/**
 * 职责：渲染本地离线音频转写面板（基于本机 `whisper.cpp` 解码并可一键追加至对话草稿）。
 * 边界与依赖：归属 `features/preview`；仅依赖 `@/core/*`、`@/ui/*` 与 `./transcription`。
 * 核心不变量：切换新文件时立即清空旧转写文本；追加操作仅写入输入框草稿而不自动发送。
 */
import { useEffect, useRef, useState } from "react";
import { FileAudio, MessageSquarePlus } from "lucide-react";
import type { TranscriptionEngine } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { Button, InlineNotice } from "@/ui/primitives";
import { AudioRefusedError, decodeSpeech, MAX_AUDIO_FILE_BYTES, speechWavBase64 } from "./transcription";

type EngineState = { status: "checking" } | { status: "ready"; engine: TranscriptionEngine } | { status: "missing"; error: unknown };

export function TranscriptionPane({ onAppendToDraft }: { onAppendToDraft?: (text: string) => void }) {
  const { t } = useI18n();
  const [engine, setEngine] = useState<EngineState>({ status: "checking" });
  const [file, setFile] = useState<File | null>(null);
  const [transcript, setTranscript] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [added, setAdded] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    ipc.checkTranscriptionEngine().then(
      (found) => { if (mounted.current) setEngine({ status: "ready", engine: found }); },
      (err) => { logWarn("transcription", "engine_unavailable", err); if (mounted.current) setEngine({ status: "missing", error: err }); },
    );
    return () => { mounted.current = false; };
  }, []);

  const maxSeconds = engine.status === "ready" ? engine.engine.maxSeconds : 0;
  const refusal = (err: AudioRefusedError) => {
    if (err.reason === "tooLarge") return t("transcription.tooLarge", { mib: MAX_AUDIO_FILE_BYTES / 1024 / 1024 });
    if (err.reason === "tooLong") return t("transcription.tooLong", { seconds: maxSeconds });
    return t(err.reason === "empty" ? "transcription.noAudio" : "transcription.unreadable");
  };

  const transcribe = async () => {
    if (!file || engine.status !== "ready" || busy) return;
    setBusy(true);
    setError(null);
    setAdded(false);
    setTranscript(null);
    try {
      const text = await ipc.transcribeAudio(speechWavBase64(await decodeSpeech(file, engine.engine.maxSeconds)));
      if (mounted.current) setTranscript(text);
    } catch (err) {
      logWarn("transcription", "transcribe_failed", err);
      if (mounted.current) setError(err instanceof AudioRefusedError ? refusal(err) : describeErrorSummary(err, t));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col gap-3 overflow-auto p-4">
      <h2 className="text-sm font-semibold text-ink-primary">{t("transcription.title")}</h2>
      <p className="text-xs leading-relaxed text-ink-muted">
        {engine.status === "ready"
          ? t("transcription.help", { engine: engine.engine.name, model: engine.engine.model, seconds: engine.engine.maxSeconds })
          : t(engine.status === "checking" ? "transcription.checking" : "transcription.unavailable")}
      </p>
      {engine.status === "missing" && <InlineNotice tone="error">{describeErrorSummary(engine.error, t)}</InlineNotice>}
      <input ref={picker} type="file" accept="audio/*" hidden aria-label={t("transcription.chooseFile")}
        onChange={(e) => {
          const picked = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (!picked) return;
          setFile(picked); setTranscript(null); setError(null); setAdded(false);
        }} />
      <div className="flex flex-wrap items-center gap-2">
        <Button size="xs" variant="outline" disabled={engine.status !== "ready" || busy} onClick={() => picker.current?.click()}>
          <FileAudio className="h-3.5 w-3.5" />{t("transcription.chooseFile")}
        </Button>
        <span className="break-all text-xs text-ink-secondary">{file ? file.name : t("transcription.noFile")}</span>
      </div>
      <div>
        <Button size="xs" variant="accent" disabled={engine.status !== "ready" || !file || busy} onClick={() => void transcribe()}>
          {t(busy ? "transcription.running" : "transcription.start")}
        </Button>
      </div>
      {error && <InlineNotice tone="error">{error}</InlineNotice>}
      {transcript !== null && (
        <div className="grid gap-3 border-t border-hairline pt-3">
          {transcript ? (
            <>
              <label className="grid gap-1 text-xs text-ink-secondary">
                {t("transcription.result")}
                <textarea className="min-h-36 w-full rounded-lg border border-hairline bg-surface p-3 text-sm leading-relaxed text-ink-primary"
                  value={transcript} onChange={(e) => { setTranscript(e.target.value); setAdded(false); }} />
              </label>
              {onAppendToDraft && (
                <div className="flex flex-wrap items-center gap-2">
                  <Button size="xs" variant="outline" disabled={!transcript.trim()} onClick={() => { onAppendToDraft(transcript.trim()); setAdded(true); }}>
                    <MessageSquarePlus className="h-3.5 w-3.5" />{t("transcription.addToDraft")}
                  </Button>
                  {added && <span role="status" className="text-xs text-ink-muted">{t("transcription.added")}</span>}
                </div>
              )}
            </>
          ) : <p role="status" className="text-xs text-ink-muted">{t("transcription.silent")}</p>}
        </div>
      )}
    </div>
  );
}
