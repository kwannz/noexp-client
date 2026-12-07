/**
 * 职责：已完成回复的 GFM Markdown 渲染与可交互产物卡片（一键预览、代码折叠、下载与复制）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `react-markdown`、`remark-gfm`、`@/core/markdown` 与 `@/ui/*`。
 * 核心不变量/约束：超过 24 行的可预览产物默认折叠为卡片；按顺序精确对齐 `extractPreviewableArtifacts` ID。
 */
import { memo, type MouseEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Check, Code2, Copy, Download, Play, Sparkles } from "lucide-react";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import { extractArtifactTitle, extractPreviewableArtifacts, isPreviewableLanguage } from "@/core/markdown";
import { isTauriRuntime } from "@/core/transport";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { Button, Tooltip } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/utils";

const CODE_COPY_RESET_MS = 1800;
const SAFE_LINK_PROTOCOLS = new Set(["http:", "https:", "mailto:"]);

function resolveSafeLink(href: string | undefined): { url: string; protocol: string } | null {
  if (!href) return null;
  const trimmed = href.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    if (!SAFE_LINK_PROTOCOLS.has(parsed.protocol)) return null;
    return { url: trimmed, protocol: parsed.protocol };
  } catch {
    return null;
  }
}

function MarkdownLink({ href, children }: { href?: string; children?: ReactNode }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);
  useEffect(() => () => { if (timerRef.current !== null) window.clearTimeout(timerRef.current); }, []);

  const safe = resolveSafeLink(href);
  if (!safe) {
    return <span className="text-ink-secondary">{children}</span>;
  }

  const isDesktopExternal = isTauriRuntime() && (safe.protocol === "http:" || safe.protocol === "https:");

  const handleClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (!isDesktopExternal) return;
    e.preventDefault();
    const markCopied = () => {
      setCopied(true);
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        setCopied(false);
      }, CODE_COPY_RESET_MS);
    };
    if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(safe.url).then(markCopied, () => {
        void copyToClipboard(safe.url).then((ok) => { if (ok) markCopied(); });
      });
    } else {
      void copyToClipboard(safe.url).then((ok) => { if (ok) markCopied(); });
    }
  };

  return (
    <a
      href={safe.url}
      target={isDesktopExternal ? undefined : "_blank"}
      rel={isDesktopExternal ? undefined : "noopener noreferrer"}
      title={copied ? t("account.linkCopied") : isDesktopExternal ? `${t("account.copyLink")}: ${safe.url}` : safe.url}
      onClick={handleClick}
      className="text-accent-cool underline decoration-accent-cool/40 underline-offset-2 hover:opacity-85"
    >
      {children}
      {copied && (
        <span
          role="status"
          className="ml-1 inline-flex items-center gap-0.5 rounded bg-[var(--accent-emerald-soft)] px-1 py-0.5 text-[10.5px] font-medium text-accent-emerald no-underline"
        >
          <Check className="h-2.5 w-2.5" strokeWidth={2} />
          {t("account.linkCopied")}
        </span>
      )}
    </a>
  );
}

function CodeBlockView({
  language, code, messageId, resolvedArtifact, onPreview,
}: {
  language: string;
  code: string;
  messageId: string;
  resolvedArtifact?: ArtifactPreview | null;
  onPreview: (artifact: ArtifactPreview) => void;
}) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);
  useEffect(() => () => { if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current); }, []);

  const previewable = isPreviewableLanguage(language);
  const lineCount = useMemo(() => code.split("\n").length, [code]);
  const [expanded, setExpanded] = useState(!previewable || lineCount <= 24);
  const artifactTitle = useMemo(
    () => resolvedArtifact?.title ?? (previewable ? extractArtifactTitle(language, code) : ""),
    [resolvedArtifact?.title, previewable, language, code],
  );

  const handleCopy = async () => {
    if (!(await copyToClipboard(code))) return;
    setCopied(true);
    if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
    copyTimerRef.current = window.setTimeout(() => { copyTimerRef.current = null; setCopied(false); }, CODE_COPY_RESET_MS);
  };

  const handleDownload = () => {
    const ext = language === "slides" ? "md" : language === "svg" ? "svg" : language === "tsx" || language === "jsx" ? language : "html";
    triggerTextDownload(code, buildExportFilename(artifactTitle, ext, { fallback: "artifact" }), "text/plain;charset=utf-8");
  };

  const CopyContent = copied ? (
    <><Check key="copied" className="h-3 w-3 text-accent-emerald animate-icon-morph" strokeWidth={1.5} /><span className="text-accent-emerald">{t("common.copied")}</span></>
  ) : (
    <><Copy key="copy" className="h-3 w-3" strokeWidth={1.5} /><span>{t("common.copy")}</span></>
  );

  if (previewable) {
    return (
      <div className="my-3.5 rounded-2xl overflow-hidden bg-surface border border-hairline shadow-sm">
        <div className="flex flex-wrap items-center justify-between gap-2.5 px-4 py-3 bg-elevated/60 border-b border-hairline">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="h-8 w-8 rounded-xl bg-[var(--accent-warm-soft)] border border-accent-warm/30 flex items-center justify-center shrink-0">
              <Sparkles className="h-4 w-4 text-accent-warm" />
            </div>
            <div className="min-w-0">
              <div className="text-[13px] font-semibold text-ink-primary truncate">{artifactTitle}</div>
              <div className="flex items-center gap-2 text-[11px] font-mono text-ink-muted">
                <span className="uppercase">{language}</span><span>·</span>
                <span className="tabular-nums">{t(lineCount === 1 ? "artifact.lineOne" : "artifact.lineOther", { count: lineCount })}</span>
                <span>·</span><span>{t("artifact.interactive")}</span>
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <Button variant="accent" size="xs" className="h-7 px-2.5" onClick={() => onPreview(resolvedArtifact ?? {
              id: `${messageId}-0-${language.toLowerCase()}-${code.length}`, title: artifactTitle, language: language.toLowerCase(), code, messageId,
            })}>
              <Play className="h-3 w-3 fill-current" />{t("artifact.openStudio")}
            </Button>
            <Button variant="outline" size="xs" className="h-7 px-2" onClick={() => setExpanded((e) => !e)}>
              <Code2 className="h-3 w-3" />{expanded ? t("common.hide") : t("common.code")}
            </Button>
            <Tooltip label={t("artifact.downloadFile")} side="top">
              <Button variant="ghost" size="icon" className="h-7 w-7" onClick={handleDownload} aria-label={t("artifact.downloadAria")}>
                <Download className="h-3.5 w-3.5" />
              </Button>
            </Tooltip>
            <Button variant="ghost" size="xs" className="h-7" onClick={handleCopy}>{CopyContent}</Button>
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
    <div className="my-3 rounded-[6px] overflow-hidden bg-surface border border-hairline">
      <div className="flex items-center justify-between px-3.5 py-2 bg-elevated/50 border-b border-hairline">
        <span className="font-mono text-[11px] uppercase tracking-wider text-ink-muted">{language || "text"}</span>
        <Button variant="ghost" size="xs" onClick={handleCopy}>{CopyContent}</Button>
      </div>
      <pre className="p-3.5 overflow-x-auto text-[12.5px] leading-[1.6] font-mono text-ink-primary">
        <code>{code}</code>
      </pre>
    </div>
  );
}

export const MarkdownMessage = memo(function MarkdownMessage({
  content, messageId, onPreviewArtifact,
}: {
  content: string;
  messageId: string;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
}) {
  const messageArtifacts = useMemo(() => extractPreviewableArtifacts(content, messageId), [content, messageId]);
  let previewCursor = 0;

  return (
    <ReactMarkdown remarkPlugins={[remarkGfm]} components={{
      h1: ({ children }) => <h1 className="text-[19px] font-semibold tracking-tight text-ink-primary mt-4 first:mt-0 mb-2">{children}</h1>,
      h2: ({ children }) => <h2 className="text-[16.5px] font-semibold tracking-tight text-ink-primary mt-4 first:mt-0 mb-2">{children}</h2>,
      h3: ({ children }) => <h3 className="text-[15px] font-semibold tracking-tight text-ink-primary mt-3.5 first:mt-0 mb-1.5">{children}</h3>,
      p: ({ children }) => <p className="my-2.5 first:mt-0 last:mb-0 text-ink-primary">{children}</p>,
      ul: ({ children }) => <ul className="my-2.5 pl-5 list-disc space-y-1.5 text-ink-primary/90">{children}</ul>,
      ol: ({ children }) => <ol className="my-2.5 pl-5 list-decimal space-y-1.5 text-ink-primary/90">{children}</ol>,
      li: ({ children }) => <li className="leading-[1.65]">{children}</li>,
      blockquote: ({ children }) => <blockquote className="my-3 pl-3.5 border-l-2 border-accent-warm/60 text-ink-secondary italic">{children}</blockquote>,
      hr: () => <hr className="my-4 border-hairline" />,
      a: ({ href, children }) => <MarkdownLink href={href}>{children}</MarkdownLink>,
      table: ({ children }) => (
        <div className="my-3 overflow-x-auto rounded-xl border border-hairline">
          <table className="w-full border-collapse text-left text-[12.5px]">{children}</table>
        </div>
      ),
      thead: ({ children }) => <thead className="bg-surface text-ink-secondary border-b border-hairline">{children}</thead>,
      th: ({ children }) => <th className="px-3 py-2 font-medium text-[11.5px] uppercase tracking-wider">{children}</th>,
      td: ({ children }) => <td className="px-3 py-2 border-t border-hairline text-ink-primary/90">{children}</td>,
      pre: ({ children }) => <>{children}</>,
      code: ({ className, children, ...props }) => {
        const text = String(children ?? "").replace(/\n$/, "");
        const langMatch = /language-([^\s]+)/.exec(className || "");
        if (langMatch || text.includes("\n")) {
          const lang = langMatch?.[1] ?? "text";
          let resolvedArtifact: ArtifactPreview | null = null;
          if (isPreviewableLanguage(lang)) {
            const candidate = messageArtifacts[previewCursor];
            if (candidate && candidate.language === lang.toLowerCase() && candidate.code === text) {
              resolvedArtifact = candidate;
              previewCursor++;
            } else {
              resolvedArtifact = messageArtifacts.find((a) => a.language === lang.toLowerCase() && a.code === text) ?? null;
            }
          }
          return <CodeBlockView language={lang} code={text} messageId={messageId} resolvedArtifact={resolvedArtifact} onPreview={onPreviewArtifact} />;
        }
        return (
          <code {...props} className="font-mono text-[12.5px] px-1.5 py-0.5 rounded bg-surface border border-hairline text-accent-warm">
            {children}
          </code>
        );
      },
    }}>
      {content}
    </ReactMarkdown>
  );
});
