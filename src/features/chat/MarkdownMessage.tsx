import { memo, useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Check, Code2, Copy, Download, Play, Sparkles } from "lucide-react";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import {
  extractArtifactTitle,
  extractPreviewableArtifacts,
  isPreviewableLanguage,
} from "@/core/markdown";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { copyToClipboard } from "@/ui/utils";
import { Button, Tooltip } from "@/ui/primitives";

const CODE_COPY_RESET_MS = 1800;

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
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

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
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        copyTimerRef.current = null;
        setCopied(false);
      }, CODE_COPY_RESET_MS);
    }
  };

  const handleDownload = () => {
    const ext =
      language === "slides"
        ? "md"
        : language === "svg"
        ? "svg"
        : language === "tsx" || language === "jsx"
          ? language
          : "html";
    const filename = buildExportFilename(artifactTitle, ext, {
      fallback: "artifact",
    });
    triggerTextDownload(code, filename, "text/plain;charset=utf-8");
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
                <span className="tabular-nums">
                  {t(lineCount === 1 ? "artifact.lineOne" : "artifact.lineOther", {
                    count: lineCount,
                  })}
                </span>
                <span>·</span>
                <span>{t("artifact.interactive")}</span>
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
              {t("artifact.openStudio")}
            </Button>

            <Button
              variant="outline"
              size="xs"
              onClick={() => setExpanded((e) => !e)}
              className="h-7 px-2"
            >
              <Code2 className="h-3 w-3" />
              {expanded ? t("common.hide") : t("common.code")}
            </Button>

            <Tooltip label={t("artifact.downloadFile")} side="top">
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7"
                onClick={handleDownload}
                aria-label={t("artifact.downloadAria")}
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
                  <span className="text-accent-emerald">{t("common.copied")}</span>
                </>
              ) : (
                <>
                  <Copy key="copy" className="h-3 w-3" />
                  {t("common.copy")}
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
    <div className="my-3 rounded-[6px] overflow-hidden bg-surface border border-hairline">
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
                strokeWidth={1.5}
              />
              <span className="text-accent-emerald">{t("common.copied")}</span>
            </>
          ) : (
            <>
              <Copy key="copy" className="h-3 w-3" strokeWidth={1.5} />
              <span>{t("common.copy")}</span>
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

export const MarkdownMessage = memo(function MarkdownMessage({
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
});
