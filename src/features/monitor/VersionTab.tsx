import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  GitCommitHorizontal,
  Loader2,
  RefreshCw,
  Tag,
} from "lucide-react";
import type { VersionMilestone } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { useGoalP3I18n } from "@/core/i18n/locales/goalP3Keys";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/utils";

const SEMVER_TAG_RE = /^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

export function isValidSemverTag(tag: string): boolean {
  return SEMVER_TAG_RE.test(tag.trim());
}

export function buildChangelogEntryDraft(params: {
  tag: string;
  summary: string;
  changes: string[];
  date?: string;
}): string {
  const date = params.date ?? new Date().toISOString().slice(0, 10);
  const lines = [`## [${params.tag.trim()}] - ${date}`];
  if (params.summary.trim()) {
    lines.push("", params.summary.trim());
  }
  const cleanChanges = params.changes.map((c) => c.trim()).filter(Boolean);
  if (cleanChanges.length > 0) {
    lines.push("", "### Changed");
    for (const item of cleanChanges) {
      lines.push(`- ${item}`);
    }
  }
  return lines.join("\n");
}

export function VersionTab() {
  const { t3 } = useGoalP3I18n();
  const [milestones, setMilestones] = useState<VersionMilestone[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [draftTag, setDraftTag] = useState("v0.4.0");
  const [draftSummary, setDraftSummary] = useState("");
  const [draftChanges, setDraftChanges] = useState("");
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const loadMilestones = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await ipc.listVersionMilestones();
      setMilestones(list);
    } catch (err) {
      setError(extractErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadMilestones();
  }, [loadMilestones]);

  const tagValid = isValidSemverTag(draftTag);

  const handleCopy = async (key: string, text: string) => {
    if (await copyToClipboard(text)) {
      setCopiedKey(key);
      setTimeout(
        () => setCopiedKey((curr) => (curr === key ? null : curr)),
        1500,
      );
    }
  };

  return (
    <div data-testid="monitor-version-tab" className="space-y-3.5">
      <div className="flex items-center justify-end">
        <Button
          size="xs"
          variant="outline"
          disabled={loading}
          onClick={() => void loadMilestones()}
        >
          <RefreshCw
            className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"}
          />
          {t3("versions.refresh")}
        </Button>
      </div>

      {error && (
        <div
          role="alert"
          className="flex items-start gap-2 rounded-xl border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose"
        >
          <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
          <span>{error}</span>
        </div>
      )}

      {loading && milestones.length === 0 ? (
        <div className="flex items-center justify-center gap-2 py-8 text-xs text-ink-muted">
          <Loader2 className="h-4 w-4 animate-spin" />
          <span>{t3("versions.refresh")}</span>
        </div>
      ) : milestones.length === 0 ? (
        <div className="rounded-xl border border-dashed border-hairline py-8 text-center text-xs text-ink-muted">
          {t3("versions.empty")}
        </div>
      ) : (
        <div className="space-y-2.5">
          {milestones.map((m) => (
            <div
              key={`${m.version}-${m.tag}`}
              data-milestone-tag={m.tag}
              className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  <GitCommitHorizontal className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                  <Badge variant="warm">{m.version}</Badge>
                  <Badge variant="cool">
                    <Tag className="h-2.5 w-2.5" />
                    {m.tag}
                  </Badge>
                  <span className="font-semibold text-ink-primary">
                    {m.title}
                  </span>
                </div>
                <span className="shrink-0 font-mono text-[10.5px] text-ink-muted">
                  {m.releasedAt.slice(0, 10)}
                </span>
              </div>

              {m.summary && (
                <p className="text-ink-secondary leading-relaxed">{m.summary}</p>
              )}

              {m.changes.length > 0 && (
                <div className="space-y-1">
                  <div className="text-[10.5px] font-medium text-ink-muted">
                    {t3("versions.changesCount", { count: m.changes.length })}
                  </div>
                  <ul className="list-disc pl-4 space-y-0.5 text-[11.5px] text-ink-secondary">
                    {m.changes.map((c, idx) => (
                      <li key={idx}>{c}</li>
                    ))}
                  </ul>
                </div>
              )}

              <div className="flex justify-end border-t border-hairline pt-1.5">
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={() =>
                    void handleCopy(
                      m.tag,
                      buildChangelogEntryDraft({
                        tag: m.tag,
                        summary: m.summary,
                        changes: m.changes,
                        date: m.releasedAt.slice(0, 10),
                      }),
                    )
                  }
                >
                  {copiedKey === m.tag ? (
                    <Check className="h-3 w-3 text-accent-emerald" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                  {copiedKey === m.tag
                    ? t3("versions.copied")
                    : t3("versions.copyMarkdown")}
                </Button>
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Next Release CHANGELOG Draft Helper (validates vX.Y.Z, copies Markdown cleanly) */}
      <section className="rounded-xl border border-hairline bg-subtle/40 p-3 space-y-2 text-xs">
        <div className="font-semibold text-ink-primary">
          {t3("versions.draftTitle")}
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <label className="space-y-1">
            <span className="text-ink-secondary">
              {t3("versions.tagLabel")}
            </span>
            <input
              type="text"
              value={draftTag}
              onChange={(e) => setDraftTag(e.target.value)}
              className="h-7 w-full rounded-lg border border-hairline bg-surface px-2 font-mono text-xs text-ink-primary"
            />
          </label>
          <label className="space-y-1">
            <span className="text-ink-secondary">
              {t3("versions.summaryLabel")}
            </span>
            <input
              type="text"
              value={draftSummary}
              onChange={(e) => setDraftSummary(e.target.value)}
              className="h-7 w-full rounded-lg border border-hairline bg-surface px-2 text-xs text-ink-primary"
            />
          </label>
        </div>
        {!tagValid && (
          <p className="text-[11px] text-accent-rose">
            {t3("versions.invalidTag")}
          </p>
        )}
        <label className="block space-y-1">
          <span className="text-ink-secondary">
            {t3("versions.changesLabel")}
          </span>
          <textarea
            rows={3}
            value={draftChanges}
            onChange={(e) => setDraftChanges(e.target.value)}
            className="w-full rounded-lg border border-hairline bg-surface p-2 text-xs text-ink-primary"
          />
        </label>
        <div className="flex justify-end">
          <Button
            size="xs"
            variant="accent"
            disabled={!tagValid}
            onClick={() =>
              void handleCopy(
                "draft",
                buildChangelogEntryDraft({
                  tag: draftTag,
                  summary: draftSummary,
                  changes: draftChanges.split("\n"),
                }),
              )
            }
          >
            {copiedKey === "draft" ? (
              <Check className="h-3 w-3" />
            ) : (
              <Copy className="h-3 w-3" />
            )}
            {copiedKey === "draft"
              ? t3("versions.copied")
              : t3("versions.copyMarkdown")}
          </Button>
        </div>
      </section>
    </div>
  );
}
