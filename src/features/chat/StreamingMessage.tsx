/**
 * 职责：60Hz 增量追加式代码块切分状态机与唯一订阅 `StreamingBufferSlice` 的轻量级流式消息渲染器（`STREAM-60HZ`）。
 * 边界与依赖：归属 `src/features/chat/`，仅依赖 `./ReasoningAndTrace`、`./store`（`useStreamingBufferStore`）与 `@/core/bindings`。
 * 核心不变量/约束：已换行闭合的代码块永久定型不重扫（每帧工作量严格 `O(delta)`）；任意分块切分与全量扫描输出逐块严格一致。
 */
import { memo, useMemo, useRef } from "react";
import type { RunPhase } from "@/core/bindings";
import { LiveAgentTrace, ReasoningCard } from "@/features/chat/ReasoningAndTrace";
import { useStreamingBufferStore } from "@/features/chat/store";
import { fromLiveToolItem, ToolExecutionList } from "@/features/chat/ToolExecutionCard";

export type StreamingBlock = { kind: "text"; text: string } | { kind: "code"; language: string; code: string };

const OPEN_FENCE_RE = /^([`~]{3,})(.*)$/;

interface OpenFenceState { char: string; len: number; language: string; openLineOffset: number; bodyStartOffset: number; }

export interface StreamingBlockScanner {
  push: (content: string) => StreamingBlock[];
  reset: () => void;
}

function parseOpeningFence(line: string, lineOffset: number, bodyStartOffset: number): OpenFenceState | null {
  const match = OPEN_FENCE_RE.exec(line);
  if (!match) return null;
  const fence = match[1];
  const char = fence[0];
  const rawInfo = match[2].trim();
  if (char === "`" && rawInfo.includes("`")) return null;
  return { char, len: fence.length, language: rawInfo.split(/\s+/)[0] ?? "", openLineOffset: lineOffset, bodyStartOffset };
}

function isClosingFence(line: string, char: string, minLen: number): boolean {
  if (line.length < minLen) return false;
  let k = 0;
  while (k < line.length && line[k] === char) k += 1;
  return k >= minLen && line.slice(k).trim().length === 0;
}

export function createStreamingBlockScanner(): StreamingBlockScanner {
  let committedSource = "";
  let committedPos = 0;
  let blockStartOffset = 0;
  let openFence: OpenFenceState | null = null;
  let committedBlocks: StreamingBlock[] = [];

  const reset = () => { committedSource = ""; committedPos = 0; blockStartOffset = 0; openFence = null; committedBlocks = []; };

  const closeFenceInto = (target: StreamingBlock[], source: string, fence: OpenFenceState, closeLineOffset: number) => {
    if (fence.openLineOffset > blockStartOffset) {
      const priorText = source.slice(blockStartOffset, fence.openLineOffset - 1);
      if (priorText.length > 0) target.push({ kind: "text", text: priorText });
    }
    const code = closeLineOffset > fence.bodyStartOffset ? source.slice(fence.bodyStartOffset, closeLineOffset - 1) : "";
    target.push({ kind: "code", language: fence.language, code });
  };

  const push = (content: string): StreamingBlock[] => {
    if (!content) { reset(); return []; }
    if (content.length < committedPos || (committedPos > 0 && !content.startsWith(committedSource))) reset();

    const lastNewline = content.lastIndexOf("\n");
    if (lastNewline >= committedPos) {
      let pos = committedPos;
      while (pos <= lastNewline) {
        const nl = content.indexOf("\n", pos);
        if (nl === -1 || nl > lastNewline) break;
        const line = content.slice(pos, nl);
        const nextPos = nl + 1;
        if (openFence !== null) {
          if (isClosingFence(line, openFence.char, openFence.len)) {
            closeFenceInto(committedBlocks, content, openFence, pos);
            openFence = null;
            blockStartOffset = nextPos;
          }
        } else {
          openFence = parseOpeningFence(line, pos, nextPos);
        }
        pos = nextPos;
      }
      committedPos = lastNewline + 1;
      committedSource = content.slice(0, committedPos);
    }

    const tailLine = content.slice(committedPos);
    const out = committedBlocks.slice();
    if (openFence !== null && isClosingFence(tailLine, openFence.char, openFence.len)) {
      closeFenceInto(out, content, openFence, committedPos);
      return out;
    }
    const trailing = content.slice(blockStartOffset);
    if (trailing.length > 0) out.push({ kind: "text", text: trailing });
    return out;
  };

  return { push, reset };
}

export function splitStreamingBlocks(content: string): StreamingBlock[] {
  return createStreamingBlockScanner().push(content);
}

const StreamingBlockView = memo(function StreamingBlockView({ block }: { block: StreamingBlock }) {
  return block.kind === "code" ? (
    <div data-streaming-block="code" data-language={block.language || "text"} className="my-3 rounded-xl overflow-hidden bg-surface border border-hairline">
      <div className="flex items-center justify-between px-3.5 py-2 bg-elevated/50 border-b border-hairline">
        <span className="font-mono text-[11px] uppercase tracking-wider text-ink-muted">{block.language || "text"}</span>
      </div>
      <pre className="p-3.5 overflow-x-auto text-[12.5px] leading-[1.6] font-mono text-ink-primary"><code>{block.code}</code></pre>
    </div>
  ) : (
    <div data-streaming-block="text" className="whitespace-pre-wrap break-words text-ink-primary">{block.text}</div>
  );
});

export const StreamingMessage = memo(function StreamingMessage({
  content, messageId, reasoning, phase, phaseDetail, reasoningDurationMs,
}: {
  content: string; messageId?: string; reasoning?: string | null; phase?: RunPhase; phaseDetail?: string | null; reasoningDurationMs?: number | null;
}) {
  const buffered = useStreamingBufferStore((s) => (messageId ? s.byMessageId[messageId] : undefined));
  const liveTools = useStreamingBufferStore((s) => (messageId ? s.toolCallsByMessage[messageId] : undefined));
  const normalizedTools = useMemo(() => (liveTools ?? []).map(fromLiveToolItem), [liveTools]);
  const liveContent = buffered ? buffered.content : content;
  const liveReasoning = buffered ? (buffered.reasoning || reasoning || "") : (reasoning ?? "");
  const scannerRef = useRef<StreamingBlockScanner | null>(null);
  if (messageId && scannerRef.current === null) scannerRef.current = createStreamingBlockScanner();

  const blocks = useMemo(
    () => (scannerRef.current ? scannerRef.current.push(liveContent) : splitStreamingBlocks(liveContent)),
    [liveContent],
  );
  const body = blocks.length > 0 ? (
    <div data-render-mode="streaming" className="space-y-2.5">
      {blocks.map((block, idx) => <StreamingBlockView key={`${block.kind}-${idx}`} block={block} />)}
    </div>
  ) : null;

  if (!phase) return body;
  return (
    <>
      <LiveAgentTrace phase={phase} phaseDetail={phaseDetail} contentLength={liveContent.length} reasoningLength={liveReasoning.length} />
      {Boolean(liveReasoning) && <ReasoningCard reasoning={liveReasoning} durationMs={reasoningDurationMs} isStreaming={!liveContent} />}
      <ToolExecutionList items={normalizedTools} />
      {body}
    </>
  );
});
