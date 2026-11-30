import { useEffect, useRef, useState } from "react";
import { Activity, Brain, ChevronDown } from "lucide-react";
import type { HarnessPhase } from "@/core/bindings";
import { cn, estimateTokens, formatTokens } from "@/lib/utils";

export function LiveAgentTrace({
  phase,
  contentLength,
  reasoningLength,
}: {
  phase: HarnessPhase;
  contentLength: number;
  reasoningLength: number;
}) {
  const startedAtRef = useRef<number>(Date.now());
  const [elapsedMs, setElapsedMs] = useState(0);

  useEffect(() => {
    startedAtRef.current = Date.now();
    const timer = window.setInterval(() => {
      setElapsedMs(Date.now() - startedAtRef.current);
    }, 150);
    return () => window.clearInterval(timer);
  }, []);

  const estTok = Math.max(
    1,
    Math.round((contentLength + reasoningLength) / 4),
  );
  const secs = Math.max(0.2, elapsedMs / 1000);
  const tokPerSec = Math.round(estTok / secs);

  const label =
    phase === "compiling_prompt"
      ? "Compiling context"
      : phase === "executing_tool"
        ? "Running browser tool"
        : phase === "self_healing"
          ? "Retrying gateway automatically"
          : phase === "awaiting_approval"
            ? "Paused for approval"
            : contentLength > 0
              ? "Streaming live response"
              : "Reasoning";

  return (
    <div className="mb-2.5 inline-flex items-center gap-2 rounded-full bg-surface border border-hairline px-3 py-1 text-[11.5px] shadow-sm animate-surface-enter">
      <span className="h-2 w-2 rounded-full bg-accent-warm animate-breath-glow shrink-0" />
      <Activity className="h-3 w-3 text-accent-warm shrink-0" />
      <span className="font-medium text-ink-primary">{label}</span>
      <span className="text-ink-muted font-mono text-[10.5px] tabular-nums">
        · {secs.toFixed(1)}s
      </span>
      {contentLength + reasoningLength > 12 && (
        <span className="text-ink-muted font-mono text-[10.5px] tabular-nums">
          · ~{tokPerSec} tok/s
        </span>
      )}
    </div>
  );
}

export function ReasoningCard({
  reasoning,
  durationMs,
  isStreaming,
}: {
  reasoning: string;
  durationMs: number | null | undefined;
  isStreaming: boolean;
}) {
  const [expanded, setExpanded] = useState(isStreaming);
  const [elapsedMs, setElapsedMs] = useState<number>(durationMs ?? 0);
  const startedAtRef = useRef<number | null>(null);

  useEffect(() => {
    if (isStreaming) {
      setExpanded(true);
      if (startedAtRef.current === null) {
        startedAtRef.current = Date.now();
      }
      const timer = window.setInterval(() => {
        if (startedAtRef.current !== null) {
          setElapsedMs(Date.now() - startedAtRef.current);
        }
      }, 100);
      return () => window.clearInterval(timer);
    } else {
      if (typeof durationMs === "number" && durationMs > 0) {
        setElapsedMs(durationMs);
      } else if (startedAtRef.current !== null) {
        setElapsedMs(Date.now() - startedAtRef.current);
      }
      startedAtRef.current = null;
    }
  }, [isStreaming, durationMs]);

  const displayMs =
    !isStreaming && typeof durationMs === "number" && durationMs > 0
      ? durationMs
      : elapsedMs;
  const secondsText = `${(Math.max(100, displayMs) / 1000).toFixed(1)}s`;
  const tokenHint = estimateTokens(reasoning);

  return (
    <div className="mb-3 rounded-xl bg-surface border border-hairline overflow-hidden">
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((e) => !e)}
        className="w-full flex items-center justify-between px-3 py-2 text-left hover:bg-subtle transition-colors"
      >
        <div className="flex items-center gap-2 min-w-0">
          <span
            className={cn(
              "h-2 w-2 rounded-full shrink-0",
              isStreaming
                ? "bg-accent-warm animate-breath-glow"
                : "bg-accent-cool/80",
            )}
          />
          <Brain className="h-3.5 w-3.5 text-ink-secondary shrink-0" />
          <span
            className={cn(
              "text-[12px] font-medium tabular-nums",
              isStreaming ? "shimmer-text" : "text-ink-secondary",
            )}
          >
            {isStreaming
              ? `Thinking · ${secondsText}`
              : displayMs > 0
                ? `Thought for ${secondsText}`
                : "Reasoning"}
          </span>
          <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
            ~{formatTokens(tokenHint)} tok
          </span>
        </div>
        <ChevronDown
          className={cn(
            "h-3.5 w-3.5 text-ink-muted transition-transform duration-[180ms] ease-spring",
            expanded && "rotate-180",
          )}
        />
      </button>

      <div
        className={cn(
          "grid transition-[grid-template-rows,opacity] duration-[220ms] ease-spring",
          expanded ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
        )}
      >
        <div className="overflow-hidden">
          <div className="px-3.5 pb-3 pt-1.5 border-t border-hairline text-[12px] leading-relaxed text-ink-secondary whitespace-pre-wrap font-mono">
            {reasoning || "…"}
          </div>
        </div>
      </div>
    </div>
  );
}
