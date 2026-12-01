import { memo, useMemo } from "react";

export type StreamingBlock =
  | { kind: "text"; text: string }
  | { kind: "code"; language: string; code: string };

const OPEN_FENCE_RE = /^([`~]{3,})(.*)$/;

/**
 * Single-pass O(n) splitter for in-flight streaming assistant output (M13 #10).
 * Extracts already-closed fenced code blocks cleanly while leaving plain text
 * and any still-unclosed trailing code fence as lightweight text blocks.
 */
export function splitStreamingBlocks(content: string): StreamingBlock[] {
  if (!content) return [];

  const lines = content.split("\n");
  const blocks: StreamingBlock[] = [];
  let textLines: string[] = [];

  const flushText = () => {
    if (textLines.length === 0) return;
    const joined = textLines.join("\n");
    if (joined.length > 0) {
      blocks.push({ kind: "text", text: joined });
    }
    textLines = [];
  };

  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const openMatch = OPEN_FENCE_RE.exec(line);
    if (openMatch) {
      const fence = openMatch[1];
      const fenceChar = fence[0];
      const fenceLen = fence.length;
      const rawInfo = openMatch[2].trim();
      // Backtick info strings cannot contain backticks per CommonMark
      const validOpen = fenceChar !== "`" || !rawInfo.includes("`");

      if (validOpen) {
        let closeIdx = -1;
        for (let j = i + 1; j < lines.length; j += 1) {
          const candidate = lines[j];
          if (candidate.startsWith(fenceChar.repeat(fenceLen))) {
            let k = fenceLen;
            while (k < candidate.length && candidate[k] === fenceChar) {
              k += 1;
            }
            if (candidate.slice(k).trim().length === 0) {
              closeIdx = j;
              break;
            }
          }
        }

        if (closeIdx !== -1) {
          flushText();
          const language = rawInfo.split(/\s+/)[0] ?? "";
          const code = lines.slice(i + 1, closeIdx).join("\n");
          blocks.push({ kind: "code", language, code });
          i = closeIdx + 1;
          continue;
        }
      }
    }

    textLines.push(line);
    i += 1;
  }

  flushText();
  return blocks;
}

/**
 * Lightweight streaming renderer (M13 #10): renders plain text + already-closed
 * fenced code blocks without running ReactMarkdown/remarkGfm or delegation-card
 * parsing on every streaming frame.
 */
export const StreamingMessage = memo(function StreamingMessage({
  content,
}: {
  content: string;
}) {
  const blocks = useMemo(() => splitStreamingBlocks(content), [content]);

  return (
    <div data-render-mode="streaming" className="space-y-2.5">
      {blocks.map((block, idx) =>
        block.kind === "code" ? (
          <div
            key={`code-${idx}`}
            data-streaming-block="code"
            data-language={block.language || "text"}
            className="my-3 rounded-xl overflow-hidden bg-surface border border-hairline"
          >
            <div className="flex items-center justify-between px-3.5 py-2 bg-elevated/50 border-b border-hairline">
              <span className="font-mono text-[11px] uppercase tracking-wider text-ink-muted">
                {block.language || "text"}
              </span>
            </div>
            <pre className="p-3.5 overflow-x-auto text-[12.5px] leading-[1.6] font-mono text-ink-primary">
              <code>{block.code}</code>
            </pre>
          </div>
        ) : (
          <div
            key={`text-${idx}`}
            data-streaming-block="text"
            className="whitespace-pre-wrap break-words text-ink-primary"
          >
            {block.text}
          </div>
        ),
      )}
    </div>
  );
});
