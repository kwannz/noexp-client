/**
 * 职责：流式阶段实时速率指示条（`LiveAgentTrace`）与可折叠推理思考过程卡片（`ReasoningCard`）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/ui/phase` 与 `@/ui/utils`。
 * 核心不变量/约束：折叠过渡使用 `grid-template-rows` 避免布局跳动；完成后优先展示服务端实测耗时。
 */
import { useEffect, useRef, useState } from "react";
import { Activity, Brain, ChevronDown } from "lucide-react";
import type { RunPhase } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { getRunPhaseLabel } from "@/ui/phase";
import { cn, estimateTokens, formatTokens } from "@/ui/utils";

import { useChatStore } from "@/features/chat/store";

export function LiveAgentTrace({
  phase,
  phaseDetail,
  contentLength,
  reasoningLength,
}: {
  phase: RunPhase;
  phaseDetail?: string | null;
  contentLength: number;
  reasoningLength: number;
}) {
  const { t } = useI18n();
  const startedAtRef = useRef<number>(Date.now());
  const [elapsedMs, setElapsedMs] = useState(0);

  useEffect(() => {
    startedAtRef.current = Date.now();
    const timer = window.setInterval(() => setElapsedMs(Date.now() - startedAtRef.current), 150);
    return () => window.clearInterval(timer);
  }, []);

  const estTok = Math.max(1, Math.round((contentLength + reasoningLength) / 4));
  const secs = Math.max(0.2, elapsedMs / 1000);
  const baseLabel = getRunPhaseLabel(phase, { hasContent: contentLength > 0, hasReasoning: reasoningLength > 0, t });
  const label = phase === "executing_tool" && phaseDetail ? `${baseLabel} · ${phaseDetail}` : baseLabel;

  return (
    <div className="mb-2.5 inline-flex items-center gap-2 rounded-[6px] bg-surface border border-hairline px-2.5 py-1 text-[11.5px] animate-surface-enter">
      <span className="h-1.5 w-1.5 rounded-full bg-accent-warm animate-breath-glow shrink-0" />
      <Activity className="h-3 w-3 text-ink-muted shrink-0" strokeWidth={1.5} />
      <span className="font-medium text-ink-primary">{label}</span>
      <span className="text-ink-muted font-mono text-[10.5px] tabular-nums">· {secs.toFixed(1)}s</span>
      {contentLength + reasoningLength > 12 && (
        <span className="text-ink-muted font-mono text-[10.5px] tabular-nums">· ~{Math.round(estTok / secs)} tok/s</span>
      )}
    </div>
  );
}

export function ReasoningCard({ reasoning, durationMs, isStreaming }: { reasoning: string; durationMs: number | null | undefined; isStreaming: boolean }) {
  const { t } = useI18n();
  const globalExpanded = useChatStore((s) => s.thinkingBlocksExpanded);
  const globalEpoch = useChatStore((s) => s.thinkingBlocksEpoch);
  const [expanded, setExpanded] = useState(isStreaming || globalExpanded);
  const [elapsedMs, setElapsedMs] = useState<number>(durationMs ?? 0);
  const startedAtRef = useRef<number | null>(null);
  const seenEpochRef = useRef<number>(globalEpoch);

  useEffect(() => {
    if (seenEpochRef.current !== globalEpoch) {
      seenEpochRef.current = globalEpoch;
      setExpanded(globalExpanded);
    }
  }, [globalExpanded, globalEpoch]);

  useEffect(() => {
    if (isStreaming) {
      setExpanded(true);
      if (startedAtRef.current === null) startedAtRef.current = Date.now();
      const timer = window.setInterval(() => {
        if (startedAtRef.current !== null) setElapsedMs(Date.now() - startedAtRef.current);
      }, 100);
      return () => window.clearInterval(timer);
    }
    if (typeof durationMs === "number" && durationMs > 0) setElapsedMs(durationMs);
    else if (startedAtRef.current !== null) setElapsedMs(Date.now() - startedAtRef.current);
    startedAtRef.current = null;
  }, [isStreaming, durationMs]);

  const displayMs = !isStreaming && typeof durationMs === "number" && durationMs > 0 ? durationMs : elapsedMs;
  const secondsText = `${(Math.max(100, displayMs) / 1000).toFixed(1)}s`;

  return (
    <div className="mb-3 rounded-[6px] bg-surface border border-hairline overflow-hidden">
      <button type="button" aria-expanded={expanded} onClick={() => setExpanded((e) => !e)}
        className="w-full flex items-center justify-between px-3 py-1.5 text-left hover:bg-subtle transition-colors">
        <div className="flex items-center gap-2 min-w-0">
          <span className={cn("h-1.5 w-1.5 rounded-full shrink-0", isStreaming ? "bg-accent-warm animate-breath-glow" : "bg-ink-muted/70")} />
          <Brain className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
          <span className={cn("text-[12px] font-medium tabular-nums", isStreaming ? "shimmer-text" : "text-ink-secondary")}>
            {isStreaming ? t("reasoning.thinking", { seconds: secondsText }) : displayMs > 0 ? t("reasoning.thoughtFor", { seconds: secondsText }) : t("reasoning.label")}
          </span>
          <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">~{formatTokens(estimateTokens(reasoning))} tok</span>
        </div>
        <ChevronDown className={cn("h-3.5 w-3.5 text-ink-muted transition-transform duration-base ease-spring", expanded && "rotate-180")} />
      </button>
      <div className={cn("grid transition-[grid-template-rows,opacity] duration-base ease-spring", expanded ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0")}>
        <div className="overflow-hidden">
          <div className="px-3.5 pb-3 pt-1.5 border-t border-hairline text-[12px] leading-relaxed text-ink-secondary whitespace-pre-wrap font-mono">
            {reasoning || "…"}
          </div>
        </div>
      </div>
    </div>
  );
}
