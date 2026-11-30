import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  Box,
  Check,
  ChevronLeft,
  ChevronRight,
  Code2,
  Copy,
  Eye,
  EyeOff,
  GitBranch,
  Globe,
  KeyRound,
  Layers,
  Sparkles,
} from "lucide-react";
import type {
  HarnessPhase,
  MessageNode,
  ModelSpec,
  ScenarioPreset,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { cn, copyToClipboard, formatTokens, formatUsd } from "@/ui/utils";
import { Badge, Button, Tooltip } from "@/ui/primitives";
import { MarkdownMessage } from "@/features/chat/MarkdownMessage";
import {
  LiveAgentTrace,
  ReasoningCard,
} from "@/features/chat/ReasoningAndTrace";
import { RetryModelPopover } from "@/features/chat/RetryModelPopover";
import {
  resolveQuickPromptClick,
  useChatStore,
} from "@/features/chat/store";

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
  const [pendingStarter, setPendingStarter] = useState<{
    title: string;
    prompt: string;
  } | null>(null);
  const [branchDirByParent, setBranchDirByParent] = useState<
    Record<string, -1 | 1>
  >({});

  const handleStarterCardClick = (card: { title: string; prompt: string }) => {
    const currentDraft = useChatStore.getState().currentDraft;
    if (resolveQuickPromptClick({ currentDraft }) === "confirm-with-draft") {
      setPendingStarter(card);
      return;
    }
    setPendingStarter(null);
    onQuickPrompt(card.prompt);
  };

  const confirmPendingStarter = () => {
    if (!pendingStarter) return;
    const { currentDraft, stashDraft } = useChatStore.getState();
    if (!hasApiKey && currentDraft.trim().length > 0) {
      stashDraft(currentDraft);
    }
    const promptToRun = pendingStarter.prompt;
    setPendingStarter(null);
    onQuickPrompt(promptToRun);
  };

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

          {pendingStarter && (
            <div
              role="status"
              className="mx-auto max-w-[560px] flex flex-wrap items-center justify-between gap-2.5 rounded-2xl bg-surface border border-accent-warm/45 px-4 py-2.5 text-left shadow-sm animate-surface-enter"
            >
              <div className="text-[12px] text-ink-primary min-w-0">
                <span className="font-medium">Unsent draft in composer.</span>{" "}
                <span className="text-ink-secondary">
                  {hasApiKey
                    ? `Send "${pendingStarter.title}" while keeping your draft?`
                    : `Load "${pendingStarter.title}"? Your current draft will be saved for 1-click restore.`}
                </span>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                <Button
                  variant="accent"
                  size="xs"
                  onClick={confirmPendingStarter}
                >
                  {hasApiKey ? "Send & keep draft" : "Use starter"}
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => setPendingStarter(null)}
                >
                  Cancel
                </Button>
              </div>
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
                  onClick={() => handleStarterCardClick(card)}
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
