import { useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  Activity,
  ArrowDown,
  Box,
  Brain,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Code2,
  Copy,
  Download,
  Eye,
  EyeOff,
  GitBranch,
  Globe,
  KeyRound,
  Layers,
  Play,
  RefreshCw,
  Sparkles,
} from "lucide-react";
import type {
  ArtifactPreview,
  HarnessPhase,
  MessageNode,
  ModelSpec,
  ScenarioPreset,
} from "@/types/ipc";
import { isImeComposing } from "@/lib/ime";
import {
  extractArtifactTitle,
  extractPreviewableArtifacts,
  isPreviewableLanguage,
} from "@/lib/markdown";
import {
  cn,
  copyToClipboard,
  estimateTokens,
  formatMultiplier,
  formatTokens,
  formatUsd,
} from "@/lib/utils";
import { Badge, Button, Tooltip } from "@/components/ui/primitives";

interface ChatStreamProps {
  conversationId: string | null;
  activePath: MessageNode[];
  nodes: Record<string, MessageNode>;
  models: ModelSpec[];
  activePreset: ScenarioPreset | null;
  streamingMessageId: string | null;
  harnessPhase: HarnessPhase;
  hasApiKey: boolean;
  gatewayLabel?: string;
  scrollSignal: number;
  onOpenSettings: () => void;
  onSwitchBranch: (parentId: string, childId: string) => void;
  onRetryWithModel: (assistantMessageId: string, modelId: string) => void;
  onForkFromMessage: (messageId: string) => void;
  onToggleMute: (messageId: string, muted: boolean) => void;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
  onQuickPrompt: (prompt: string) => void;
}

function CodeBlockView({
  language,
  code,
  messageId,
  resolvedArtifact,
  onPreview,
}: {
  language: string;
  code: string;
  messageId: string;
  resolvedArtifact?: ArtifactPreview | null;
  onPreview: (artifact: ArtifactPreview) => void;
}) {
  const [copied, setCopied] = useState(false);
  const previewable = isPreviewableLanguage(language);
  const lineCount = useMemo(() => code.split("\n").length, [code]);
  // Collapse long previewable artifacts (>24 lines) by default into a CREAO-style Interactive Artifact Card
  const [expanded, setExpanded] = useState(!previewable || lineCount <= 24);
  const artifactTitle = useMemo(
    () =>
      resolvedArtifact?.title ??
      (previewable ? extractArtifactTitle(language, code) : ""),
    [resolvedArtifact?.title, previewable, language, code],
  );

  const handleCopy = async () => {
    if (await copyToClipboard(code)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    }
  };

  const handleDownload = () => {
    const ext =
      language === "svg"
        ? "svg"
        : language === "tsx" || language === "jsx"
          ? language
          : "html";
    const safeName = (artifactTitle || "artifact")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "");
    const blob = new Blob([code], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${safeName || "artifact"}.${ext}`;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  if (previewable) {
    return (
      <div className="my-3.5 rounded-2xl overflow-hidden bg-surface border border-hairline shadow-sm">
        {/* CREAO-style Interactive Artifact Header Card */}
        <div className="flex flex-wrap items-center justify-between gap-2.5 px-4 py-3 bg-elevated/60 border-b border-hairline">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="h-8 w-8 rounded-xl bg-[var(--accent-warm-soft)] border border-accent-warm/30 flex items-center justify-center shrink-0">
              <Sparkles className="h-4 w-4 text-accent-warm" />
            </div>
            <div className="min-w-0">
              <div className="text-[13px] font-semibold text-ink-primary truncate">
                {artifactTitle}
              </div>
              <div className="flex items-center gap-2 text-[11px] font-mono text-ink-muted">
                <span className="uppercase">{language}</span>
                <span>·</span>
                <span className="tabular-nums">{lineCount} lines</span>
                <span>·</span>
                <span>Interactive Artifact</span>
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <Button
              variant="accent"
              size="xs"
              onClick={() =>
                onPreview(
                  resolvedArtifact ?? {
                    id: `${messageId}-0-${language.toLowerCase()}-${code.length}`,
                    title: artifactTitle,
                    language: language.toLowerCase(),
                    code,
                    messageId,
                  },
                )
              }
              className="h-7 px-2.5"
            >
              <Play className="h-3 w-3 fill-current" />
              Open Live Studio
            </Button>

            <Button
              variant="outline"
              size="xs"
              onClick={() => setExpanded((e) => !e)}
              className="h-7 px-2"
            >
              <Code2 className="h-3 w-3" />
              {expanded ? "Hide" : "Code"}
            </Button>

            <Tooltip label="Download file" side="top">
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7"
                onClick={handleDownload}
                aria-label="Download artifact code"
              >
                <Download className="h-3.5 w-3.5" />
              </Button>
            </Tooltip>

            <Button variant="ghost" size="xs" className="h-7" onClick={handleCopy}>
              {copied ? (
                <>
                  <Check
                    key="copied"
                    className="h-3 w-3 text-accent-emerald animate-icon-morph"
                  />
                  <span className="text-accent-emerald">Copied</span>
                </>
              ) : (
                <>
                  <Copy key="copy" className="h-3 w-3" />
                  Copy
                </>
              )}
            </Button>
          </div>
        </div>

        {expanded && (
          <pre className="p-3.5 max-h-[360px] overflow-auto text-[12px] leading-[1.6] font-mono text-ink-primary bg-canvas/55">
            <code>{code}</code>
          </pre>
        )}
      </div>
    );
  }

  return (
    <div className="my-3 rounded-xl overflow-hidden bg-surface border border-hairline">
      <div className="flex items-center justify-between px-3.5 py-2 bg-elevated/50 border-b border-hairline">
        <span className="font-mono text-[11px] uppercase tracking-wider text-ink-muted">
          {language || "text"}
        </span>
        <Button variant="ghost" size="xs" onClick={handleCopy}>
          {copied ? (
            <>
              <Check
                key="copied"
                className="h-3 w-3 text-accent-emerald animate-icon-morph"
              />
              <span className="text-accent-emerald">Copied</span>
            </>
          ) : (
            <>
              <Copy key="copy" className="h-3 w-3" />
              Copy
            </>
          )}
        </Button>
      </div>
      <pre className="p-3.5 overflow-x-auto text-[12.5px] leading-[1.6] font-mono text-ink-primary">
        <code>{code}</code>
      </pre>
    </div>
  );
}

function LiveAgentTrace({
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

function ReasoningCard({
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

function RetryModelPopover({
  models,
  currentModel,
  onSelect,
  onOpenChange,
}: {
  models: ModelSpec[];
  currentModel: string | null;
  onSelect: (modelId: string) => void;
  onOpenChange: (open: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const updateOpen = (next: boolean) => {
    setOpen(next);
    if (!next) setFilter("");
    onOpenChange(next);
  };

  useEffect(() => {
    if (!open) return;
    const raf = requestAnimationFrame(() => inputRef.current?.focus());
    const onDocClick = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        updateOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        updateOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocClick);
    window.addEventListener("keydown", onKey, true);
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const trimmed = filter.trim();
  const filteredModels = useMemo(() => {
    if (!trimmed) return models;
    const q = trimmed.toLowerCase();
    return models.filter(
      (m) =>
        m.id.toLowerCase().includes(q) ||
        m.name.toLowerCase().includes(q) ||
        m.provider.toLowerCase().includes(q),
    );
  }, [models, trimmed]);

  const hasExact = useMemo(
    () =>
      !trimmed ||
      models.some((m) => m.id.toLowerCase() === trimmed.toLowerCase()),
    [models, trimmed],
  );

  const handleSelectModel = (modelId: string) => {
    const clean = modelId.trim();
    if (!clean) return;
    updateOpen(false);
    onSelect(clean);
  };

  return (
    <div ref={wrapRef} className="relative">
      <Tooltip label="Switch model & retry in-place" side="top">
        <button
          type="button"
          onClick={() => updateOpen(!open)}
          className="inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.97]"
        >
          <RefreshCw className="h-3 w-3" />
          <span>Retry</span>
          <ChevronDown
            className={cn(
              "h-2.5 w-2.5 opacity-70 transition-transform duration-[180ms] ease-spring",
              open && "rotate-180",
            )}
          />
        </button>
      </Tooltip>

      {open && (
        <div className="absolute left-0 bottom-full mb-1.5 z-40 w-[268px] rounded-xl bg-surface border border-hairline shadow-popover p-1.5 space-y-1 animate-surface-enter">
          <div className="px-1.5 pt-1 text-[10px] uppercase tracking-wider text-ink-muted">
            Switch Model &amp; Retry
          </div>
          <div className="px-1">
            <input
              ref={inputRef}
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  if (trimmed && !hasExact) {
                    handleSelectModel(trimmed);
                  } else if (filteredModels.length > 0) {
                    handleSelectModel(filteredModels[0].id);
                  }
                }
              }}
              placeholder="Filter or type exact API ID…"
              className="w-full h-7 px-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
            />
          </div>
          <div className="max-h-[220px] overflow-y-auto space-y-0.5">
            {filteredModels.map((m) => (
              <button
                key={m.id}
                type="button"
                onClick={() => handleSelectModel(m.id)}
                className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg text-left text-[12px] text-ink-primary hover:bg-subtle transition-colors"
              >
                <div className="min-w-0">
                  <div className="truncate flex items-center gap-1.5">
                    <span className="truncate">{m.name}</span>
                    {m.id === currentModel && (
                      <span className="text-[10px] text-ink-muted shrink-0">
                        (same)
                      </span>
                    )}
                  </div>
                  <div className="font-mono text-[10px] text-ink-muted truncate">
                    {m.id}
                  </div>
                </div>
                <span className="font-mono text-[10.5px] tabular-nums text-accent-warm shrink-0">
                  {formatMultiplier(m.billingMultiplier)}
                </span>
              </button>
            ))}

            {trimmed && !hasExact && (
              <button
                type="button"
                onClick={() => handleSelectModel(trimmed)}
                className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg text-left text-[11.5px] bg-subtle/80 hover:bg-elevated border border-accent-warm/30 text-ink-primary transition-colors"
              >
                <span className="truncate">
                  Retry with{" "}
                  <span className="font-mono text-accent-warm">{trimmed}</span>
                </span>
                <span className="font-mono text-[10px] text-ink-muted shrink-0">
                  ↵
                </span>
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function CopyMessageButton({ content }: { content: string }) {
  const [copied, setCopied] = useState(false);

  const handleCopy = async () => {
    if (!content) return;
    if (await copyToClipboard(content)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <Tooltip label={copied ? "Copied" : "Copy message"} side="top">
      <button
        type="button"
        onClick={() => void handleCopy()}
        className="inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.97]"
      >
        {copied ? (
          <>
            <Check
              key="copied"
              className="h-3 w-3 text-accent-emerald animate-icon-morph"
            />
            <span className="text-accent-emerald">Copied</span>
          </>
        ) : (
          <>
            <Copy key="copy" className="h-3 w-3" />
            <span>Copy</span>
          </>
        )}
      </button>
    </Tooltip>
  );
}

function MarkdownMessage({
  content,
  messageId,
  onPreviewArtifact,
}: {
  content: string;
  messageId: string;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
}) {
  const messageArtifacts = useMemo(
    () => extractPreviewableArtifacts(content, messageId),
    [content, messageId],
  );
  let previewCursor = 0;

  return (
    <ReactMarkdown
      remarkPlugins={[remarkGfm]}
      components={{
        h1: ({ children }) => (
          <h1 className="text-[19px] font-semibold tracking-tight text-ink-primary mt-4 first:mt-0 mb-2">
            {children}
          </h1>
        ),
        h2: ({ children }) => (
          <h2 className="text-[16.5px] font-semibold tracking-tight text-ink-primary mt-4 first:mt-0 mb-2">
            {children}
          </h2>
        ),
        h3: ({ children }) => (
          <h3 className="text-[15px] font-semibold tracking-tight text-ink-primary mt-3.5 first:mt-0 mb-1.5">
            {children}
          </h3>
        ),
        p: ({ children }) => (
          <p className="my-2.5 first:mt-0 last:mb-0 text-ink-primary">
            {children}
          </p>
        ),
        ul: ({ children }) => (
          <ul className="my-2.5 pl-5 list-disc space-y-1.5 text-ink-primary/90">
            {children}
          </ul>
        ),
        ol: ({ children }) => (
          <ol className="my-2.5 pl-5 list-decimal space-y-1.5 text-ink-primary/90">
            {children}
          </ol>
        ),
        li: ({ children }) => <li className="leading-[1.65]">{children}</li>,
        blockquote: ({ children }) => (
          <blockquote className="my-3 pl-3.5 border-l-2 border-accent-warm/60 text-ink-secondary italic">
            {children}
          </blockquote>
        ),
        hr: () => <hr className="my-4 border-hairline" />,
        a: ({ href, children }) => (
          <a
            href={href}
            target="_blank"
            rel="noreferrer"
            className="text-accent-cool underline decoration-accent-cool/40 underline-offset-2 hover:opacity-85"
          >
            {children}
          </a>
        ),
        table: ({ children }) => (
          <div className="my-3 overflow-x-auto rounded-xl border border-hairline">
            <table className="w-full border-collapse text-left text-[12.5px]">
              {children}
            </table>
          </div>
        ),
        thead: ({ children }) => (
          <thead className="bg-surface text-ink-secondary border-b border-hairline">
            {children}
          </thead>
        ),
        th: ({ children }) => (
          <th className="px-3 py-2 font-medium text-[11.5px] uppercase tracking-wider">
            {children}
          </th>
        ),
        td: ({ children }) => (
          <td className="px-3 py-2 border-t border-hairline text-ink-primary/90">
            {children}
          </td>
        ),
        pre: ({ children }) => <>{children}</>,
        code: ({ className, children, ...props }) => {
          const text = String(children ?? "").replace(/\n$/, "");
          const langMatch = /language-([^\s]+)/.exec(className || "");
          const isBlock = Boolean(langMatch) || text.includes("\n");
          if (isBlock) {
            const lang = langMatch?.[1] ?? "text";
            let resolvedArtifact: ArtifactPreview | null = null;
            if (isPreviewableLanguage(lang)) {
              const candidate = messageArtifacts[previewCursor];
              if (
                candidate &&
                candidate.language === lang.toLowerCase() &&
                candidate.code === text
              ) {
                resolvedArtifact = candidate;
                previewCursor++;
              } else {
                resolvedArtifact =
                  messageArtifacts.find(
                    (a) => a.language === lang.toLowerCase() && a.code === text,
                  ) ?? null;
              }
            }
            return (
              <CodeBlockView
                language={lang}
                code={text}
                messageId={messageId}
                resolvedArtifact={resolvedArtifact}
                onPreview={onPreviewArtifact}
              />
            );
          }
          return (
            <code
              className="font-mono text-[12.5px] px-1.5 py-0.5 rounded bg-surface border border-hairline text-accent-warm"
              {...props}
            >
              {children}
            </code>
          );
        },
      }}
    >
      {content}
    </ReactMarkdown>
  );
}

const STARTER_CARDS = [
  {
    icon: Box,
    badge: "3D WebGL",
    title: "Interactive 3D Shenron",
    prompt:
      "Build a self-contained single-file HTML Three.js / WebGL interactive 3D Dragon Ball Shenron scene with glowing emerald scales, undulating serpentine body, 7 orbiting Dragon Balls, atmospheric lightning, and mouse orbit camera controls.",
  },
  {
    icon: Sparkles,
    badge: "Live UI",
    title: "Telemetry Dashboard",
    prompt:
      "Design a sleek interactive HTML/CSS/JS workspace metrics dashboard with live animated charts, theme support, and interactive filter controls.",
  },
  {
    icon: Code2,
    badge: "React TSX",
    title: "Offline React Component",
    prompt:
      "Build a concise React TSX task board widget with drag-free status toggles, live counters, and clean styling.",
  },
  {
    icon: Layers,
    badge: "Architecture",
    title: "System Diagram (SVG)",
    prompt:
      "Generate a crisp dark/light adaptable SVG architecture diagram for a multi-agent workspace with streaming SSE and isolated sandbox execution.",
  },
];

export function ChatStream({
  conversationId,
  activePath,
  nodes,
  models,
  activePreset,
  streamingMessageId,
  harnessPhase,
  hasApiKey,
  gatewayLabel,
  scrollSignal,
  onOpenSettings,
  onSwitchBranch,
  onRetryWithModel,
  onForkFromMessage,
  onToggleMute,
  onPreviewArtifact,
  onQuickPrompt,
}: ChatStreamProps) {
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const bottomRef = useRef<HTMLDivElement>(null);
  const [autoFollow, setAutoFollow] = useState(true);
  const [openRetryMsgId, setOpenRetryMsgId] = useState<string | null>(null);
  const [branchDirByParent, setBranchDirByParent] = useState<
    Record<string, -1 | 1>
  >({});

  useEffect(() => {
    setAutoFollow(true);
  }, [conversationId, scrollSignal]);

  const streamSignature = useMemo(() => {
    const last = activePath[activePath.length - 1];
    if (!last) return "0";
    return `${activePath.length}:${last.id}:${last.content.length}:${last.reasoning?.length ?? 0}`;
  }, [activePath]);

  const handleScroll = () => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const distanceFromBottom =
      el.scrollHeight - el.scrollTop - el.clientHeight;
    setAutoFollow(distanceFromBottom < 72);
  };

  useEffect(() => {
    if (autoFollow) {
      bottomRef.current?.scrollIntoView({
        behavior: streamingMessageId ? "auto" : "smooth",
        block: "end",
      });
    }
  }, [streamSignature, streamingMessageId, autoFollow]);

  if (activePath.length === 0) {
    return (
      <div className="flex-1 overflow-y-auto px-5 sm:px-8 py-10 flex items-center justify-center">
        <div className="w-full max-w-[700px] text-center space-y-6 animate-surface-enter">
          {/* Status / Preset Pill */}
          <div className="flex flex-wrap items-center justify-center gap-2">
            {activePreset && (
              <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface border border-hairline text-[12px] text-ink-secondary shadow-sm">
                <Sparkles className="h-3.5 w-3.5 text-accent-warm" />
                <span>Skill: {activePreset.title}</span>
              </div>
            )}
            <button
              type="button"
              onClick={onOpenSettings}
              className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface hover:bg-elevated border border-hairline text-[12px] text-ink-secondary transition-colors shadow-sm"
            >
              <span
                className={cn(
                  "h-2 w-2 rounded-full",
                  hasApiKey ? "bg-accent-emerald" : "bg-accent-warm animate-pulse",
                )}
              />
              <span>
                {hasApiKey
                  ? `Gateway · ${gatewayLabel || "Connected"}`
                  : "Connect Gateway to stream live"}
              </span>
            </button>
          </div>

          {/* Editorial Hero Title (CREAO-inspired) */}
          <div className="space-y-2.5">
            <h1 className="text-[28px] sm:text-[34px] font-semibold tracking-tight text-ink-primary leading-[1.15]">
              What are we creating today?
            </h1>
            <p className="text-[14px] text-ink-secondary max-w-[520px] mx-auto leading-relaxed">
              Stream live from any OpenAI or Anthropic gateway, render 3D WebGL
              &amp; React apps directly in{" "}
              <span className="font-medium text-ink-primary">Live Studio</span>,
              or type <span className="font-mono text-accent-warm">@</span> to
              attach skills and browser Spaces.
            </p>
          </div>

          {!hasApiKey && (
            <div className="mx-auto max-w-[480px] flex items-center justify-between gap-3 rounded-2xl bg-surface border border-accent-warm/35 px-4 py-3 text-left shadow-sm">
              <div className="flex items-center gap-2.5 min-w-0">
                <div className="h-8 w-8 rounded-xl bg-[var(--accent-warm-soft)] flex items-center justify-center shrink-0">
                  <KeyRound className="h-4 w-4 text-accent-warm" />
                </div>
                <div className="min-w-0">
                  <div className="text-[12.5px] font-semibold text-ink-primary truncate">
                    Configure your AI Gateway
                  </div>
                  <div className="text-[11.5px] text-ink-muted truncate">
                    Add Gateway URL &amp; API Key (or local Ollama) for live runs
                  </div>
                </div>
              </div>
              <Button variant="accent" size="sm" onClick={onOpenSettings}>
                Connect
              </Button>
            </div>
          )}

          {/* 2x2 Curated Showcase Cards */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1 text-left">
            {STARTER_CARDS.map((card) => {
              const Icon = card.icon;
              return (
                <button
                  key={card.title}
                  type="button"
                  onClick={() => onQuickPrompt(card.prompt)}
                  className="group p-4 rounded-2xl bg-surface hover:bg-elevated border border-hairline hover:border-strong transition-all duration-[160ms] ease-spring active:scale-[0.985] space-y-2 shadow-sm"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 text-[13px] font-semibold text-ink-primary">
                      <Icon className="h-4 w-4 text-accent-warm shrink-0" />
                      <span>{card.title}</span>
                    </div>
                    <Badge variant="neutral" className="text-[10px]">
                      {card.badge}
                    </Badge>
                  </div>
                  <p className="text-[12px] leading-relaxed text-ink-secondary line-clamp-2">
                    {card.prompt}
                  </p>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="relative flex-1 min-h-0 flex flex-col">
      <div
        ref={scrollContainerRef}
        onScroll={handleScroll}
        className="flex-1 overflow-y-auto px-4 sm:px-6 pt-6 pb-8"
      >
        <div className="mx-auto w-full max-w-[780px] space-y-6">
          {activePath.map((msg) => {
            const parent = msg.parentId ? nodes[msg.parentId] : null;
            const siblings = parent ? parent.childrenIds : [msg.id];
            const siblingIndex = siblings.indexOf(msg.id);
            const hasSiblings = parent !== null && siblings.length > 1;
            const isStreamingThis =
              streamingMessageId === msg.id &&
              harnessPhase !== "completed" &&
              harnessPhase !== "cancelled" &&
              harnessPhase !== "failed" &&
              harnessPhase !== "idle";
            const branchDir = parent ? branchDirByParent[parent.id] : undefined;
            const keepActionsVisible =
              msg.mutedFromContext || openRetryMsgId === msg.id;

            return (
              <article
                key={msg.id}
                className={cn(
                  "group relative transition-[opacity,border-color] duration-200",
                  msg.mutedFromContext && "opacity-50 hover:opacity-80",
                  branchDir === -1 && "animate-branch-left",
                  branchDir === 1 && "animate-branch-right",
                )}
              >
                {/* Role Header + Muted Badge + Sibling Switcher */}
                <div
                  className={cn(
                    "flex items-center justify-between gap-2 mb-1.5",
                    msg.role === "user" && "flex-row-reverse",
                  )}
                >
                  <div className="flex items-center gap-2">
                    <span className="text-[11.5px] font-medium text-ink-muted">
                      {msg.role === "user" ? "You" : msg.model ?? "Assistant"}
                    </span>
                    {msg.mutedFromContext && (
                      <Badge variant="neutral" className="text-[10px]">
                        <EyeOff className="h-2.5 w-2.5" />
                        Muted from context
                      </Badge>
                    )}
                  </div>

                  {hasSiblings && parent && (
                    <div className="inline-flex items-center gap-0.5 rounded-md bg-surface border border-hairline px-1 py-0.5">
                      <button
                        type="button"
                        disabled={siblingIndex <= 0}
                        onClick={() => {
                          setBranchDirByParent((prev) => ({
                            ...prev,
                            [parent.id]: -1,
                          }));
                          onSwitchBranch(parent.id, siblings[siblingIndex - 1]);
                        }}
                        className="p-0.5 rounded text-ink-secondary hover:text-ink-primary disabled:opacity-30 active:scale-95 transition-all"
                        aria-label="Previous branch"
                      >
                        <ChevronLeft className="h-3 w-3" />
                      </button>
                      <span className="font-mono text-[11px] tabular-nums text-ink-primary px-1">
                        {siblingIndex + 1}/{siblings.length}
                      </span>
                      <button
                        type="button"
                        disabled={siblingIndex >= siblings.length - 1}
                        onClick={() => {
                          setBranchDirByParent((prev) => ({
                            ...prev,
                            [parent.id]: 1,
                          }));
                          onSwitchBranch(parent.id, siblings[siblingIndex + 1]);
                        }}
                        className="p-0.5 rounded text-ink-secondary hover:text-ink-primary disabled:opacity-30 active:scale-95 transition-all"
                        aria-label="Next branch"
                      >
                        <ChevronRight className="h-3 w-3" />
                      </button>
                    </div>
                  )}
                </div>

                {/* Message Body */}
                {msg.role === "user" ? (
                  <div className="flex justify-end">
                    <div
                      className={cn(
                        "max-w-[88%] sm:max-w-[85%] rounded-2xl px-4 py-3 bg-surface border text-[14px] leading-[1.6] text-ink-primary whitespace-pre-wrap shadow-sm",
                        msg.mutedFromContext
                          ? "border-dashed border-strong"
                          : "border-hairline",
                      )}
                    >
                      {msg.attachments.length > 0 && (
                        <div className="flex flex-wrap gap-2 mb-2.5">
                          {msg.attachments.map((att) =>
                            att.kind === "image" && att.dataUrlOrPath ? (
                              <img
                                key={att.id}
                                src={att.dataUrlOrPath}
                                alt={att.name}
                                className="h-24 w-24 object-cover rounded-lg border border-hairline"
                              />
                            ) : (
                              <Badge key={att.id} variant="neutral">
                                {att.name}
                              </Badge>
                            ),
                          )}
                        </div>
                      )}
                      {msg.content}
                    </div>
                  </div>
                ) : (
                  <div
                    className={cn(
                      "rounded-2xl px-1 py-1 text-[14px] leading-[1.72] text-ink-primary",
                      msg.mutedFromContext &&
                        "pl-3 border-l-2 border-dashed border-strong",
                    )}
                  >
                    {isStreamingThis && (
                      <LiveAgentTrace
                        phase={harnessPhase}
                        contentLength={msg.content.length}
                        reasoningLength={msg.reasoning?.length ?? 0}
                      />
                    )}

                    {(msg.reasoning !== null || isStreamingThis) &&
                      (msg.reasoning || (isStreamingThis && !msg.content)) && (
                        <ReasoningCard
                          reasoning={msg.reasoning ?? ""}
                          durationMs={msg.reasoningDurationMs}
                          isStreaming={isStreamingThis && !msg.content}
                        />
                      )}

                    {!msg.content && isStreamingThis ? (
                      <div className="flex items-center gap-2 py-2 text-[13px] text-ink-secondary">
                        <Globe className="h-3.5 w-3.5 text-accent-warm animate-pulse" />
                        <span>
                          {harnessPhase === "self_healing"
                            ? "Retrying automatically…"
                            : "Connecting to gateway…"}
                        </span>
                      </div>
                    ) : !msg.content ? (
                      <div className="py-1.5 text-[12.5px] text-ink-muted italic">
                        No response received — click Retry to switch models or try again.
                      </div>
                    ) : (
                      <MarkdownMessage
                        content={msg.content}
                        messageId={msg.id}
                        onPreviewArtifact={onPreviewArtifact}
                      />
                    )}
                  </div>
                )}

                {/* Action Bar & Billing Footer */}
                <div
                  className={cn(
                    "mt-2 flex flex-wrap items-center justify-between gap-2 text-[11px]",
                    msg.role === "user" && "justify-end",
                  )}
                >
                  <div
                    className={cn(
                      "flex items-center gap-0.5 transition-opacity duration-[150ms]",
                      keepActionsVisible
                        ? "opacity-100"
                        : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [@media(hover:none)]:opacity-100",
                    )}
                  >
                    <CopyMessageButton content={msg.content} />

                    {msg.role === "assistant" && (
                      <RetryModelPopover
                        models={models}
                        currentModel={msg.model}
                        onSelect={(modelId) =>
                          onRetryWithModel(msg.id, modelId)
                        }
                        onOpenChange={(isOpen) =>
                          setOpenRetryMsgId(isOpen ? msg.id : null)
                        }
                      />
                    )}

                    <Tooltip label="Fork into a new conversation" side="top">
                      <button
                        type="button"
                        onClick={() => onForkFromMessage(msg.id)}
                        className="inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.97]"
                      >
                        <GitBranch className="h-3 w-3" />
                        <span>Fork</span>
                      </button>
                    </Tooltip>

                    <Tooltip
                      label={
                        msg.mutedFromContext
                          ? "Restore to context"
                          : "Exclude from future prompts"
                      }
                      side="top"
                    >
                      <button
                        type="button"
                        onClick={() =>
                          onToggleMute(msg.id, !msg.mutedFromContext)
                        }
                        className={cn(
                          "inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] transition-all duration-[140ms] active:scale-[0.97]",
                          msg.mutedFromContext
                            ? "bg-[var(--accent-emerald-soft)] text-accent-emerald border border-accent-emerald/30"
                            : "text-ink-secondary hover:text-ink-primary hover:bg-subtle",
                        )}
                      >
                        {msg.mutedFromContext ? (
                          <>
                            <Eye className="h-3 w-3" />
                            <span>Unmute</span>
                          </>
                        ) : (
                          <>
                            <EyeOff className="h-3 w-3" />
                            <span>Mute</span>
                          </>
                        )}
                      </button>
                    </Tooltip>
                  </div>

                  {msg.role === "assistant" && msg.tokenUsage && (
                    <div className="font-mono text-[10.5px] tabular-nums text-ink-muted flex items-center gap-1.5">
                      <span>
                        {formatTokens(msg.tokenUsage.promptTokens)} +{" "}
                        {formatTokens(msg.tokenUsage.completionTokens)} tok
                      </span>
                      <span>·</span>
                      <span className="text-ink-secondary">
                        {formatUsd(msg.tokenUsage.costUsd, 5)}
                      </span>
                      {msg.model && (
                        <>
                          <span>·</span>
                          <span>{msg.model}</span>
                        </>
                      )}
                    </div>
                  )}
                </div>
              </article>
            );
          })}
          <div ref={bottomRef} className="h-4" />
        </div>
      </div>

      {/* Scroll-lock jump button when user scrolls up */}
      {!autoFollow && (
        <div className="absolute bottom-3 left-1/2 -translate-x-1/2 z-20">
          <button
            type="button"
            onClick={() => {
              setAutoFollow(true);
              bottomRef.current?.scrollIntoView({
                behavior: "smooth",
                block: "end",
              });
            }}
            className="inline-flex items-center gap-1.5 h-7 px-3 rounded-full bg-surface border border-hairline text-[11.5px] text-ink-primary shadow-popover hover:border-strong transition-all duration-[150ms] active:scale-[0.97] animate-surface-enter"
          >
            <ArrowDown className="h-3 w-3 text-accent-warm" />
            <span>Jump to latest</span>
          </button>
        </div>
      )}
    </div>
  );
}
