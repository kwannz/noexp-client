import { useEffect, useState } from "react";
import {
  AlertCircle,
  Check,
  GitCommitHorizontal,
  Loader2,
  Sparkles,
  Upload,
} from "lucide-react";
import type { DiffFile } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Button } from "@/ui/primitives";

interface CommitFooterProps {
  conversationId: string | null;
  isGitRepo: boolean;
  files: DiffFile[];
  onCommitted: () => void;
}

export function CommitFooter({
  conversationId,
  isGitRepo,
  files,
  onCommitted,
}: CommitFooterProps) {
  const { t } = useI18n();
  const [selectedPaths, setSelectedPaths] = useState<string[]>([]);
  const [subject, setSubject] = useState("");
  const [body, setBody] = useState("");
  const [generating, setGenerating] = useState(false);
  const [committing, setCommitting] = useState(false);
  const [pushing, setPushing] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const errorView = error ? describeAppError(error, t) : null;
  const [notice, setNotice] = useState<string | null>(null);

  const filePathsKey = files.map((f) => f.path).join("\n");
  useEffect(() => {
    const nextPaths = files.map((f) => f.path);
    setSelectedPaths((prev) => {
      if (prev.length === 0) return nextPaths;
      const retained = prev.filter((p) => nextPaths.includes(p));
      const added = nextPaths.filter((p) => !prev.includes(p));
      return [...retained, ...added];
    });
  }, [filePathsKey, files]);

  if (!conversationId || !isGitRepo) {
    return null;
  }

  const togglePath = (path: string) => {
    setSelectedPaths((prev) =>
      prev.includes(path) ? prev.filter((p) => p !== path) : [...prev, path],
    );
  };

  const handleGenerateMessage = async () => {
    if (!conversationId || generating || committing || selectedPaths.length === 0) {
      return;
    }
    setGenerating(true);
    setError(null);
    setNotice(null);
    try {
      const draft = await ipc.generateCommitMessage(conversationId, selectedPaths);
      setSubject(draft.subject);
      setBody(draft.body);
      setNotice(t("review.commitDraftReady", { model: draft.model }));
    } catch (err) {
      setError(err);
    } finally {
      setGenerating(false);
    }
  };

  const handleCommit = async () => {
    if (!conversationId || committing || !subject.trim() || selectedPaths.length === 0) {
      return;
    }
    setCommitting(true);
    setError(null);
    setNotice(null);
    try {
      const sha = await ipc.commitWorkspaceChanges({
        conversationId,
        subject: subject.trim(),
        body: body.trim(),
        files: selectedPaths,
      });
      setSubject("");
      setBody("");
      setNotice(t("review.commitSuccess", { sha: sha.slice(0, 8) }));
      onCommitted();
    } catch (err) {
      setError(err);
    } finally {
      setCommitting(false);
    }
  };

  const handlePush = async () => {
    if (!conversationId || pushing || committing) return;
    setPushing(true);
    setError(null);
    setNotice(null);
    try {
      const result = await ipc.pushWorkspaceBranch(conversationId);
      setNotice(result);
    } catch (err) {
      setError(err);
    } finally {
      setPushing(false);
    }
  };

  const busy = generating || committing || pushing;

  return (
    <div
      data-testid="review-commit-footer"
      className="shrink-0 border-t border-hairline bg-subtle/40 px-3 py-2.5 space-y-2"
    >
      {errorView && (
        <div
          data-testid="review-commit-error"
          className="flex items-start gap-2 rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-[11.5px] text-accent-rose"
        >
          <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
          <span className="break-words">{errorView.summary} {errorView.nextStep}</span>
        </div>
      )}

      {notice && (
        <div
          data-testid="review-commit-notice"
          className="flex items-start gap-2 rounded-lg border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-2.5 py-1.5 text-[11.5px] text-accent-emerald"
        >
          <Check className="h-3.5 w-3.5 shrink-0 mt-0.5" />
          <span className="break-words">{notice}</span>
        </div>
      )}

      {files.length > 0 && (
        <div className="max-h-20 overflow-y-auto flex flex-wrap gap-1.5">
          {files.map((file) => {
            const checked = selectedPaths.includes(file.path);
            return (
              <label
                key={file.path}
                className="inline-flex items-center gap-1 rounded-md border border-hairline bg-elevated px-2 py-0.5 text-[11px] font-mono text-ink-secondary cursor-pointer select-none"
              >
                <input
                  type="checkbox"
                  checked={checked}
                  disabled={busy}
                  onChange={() => togglePath(file.path)}
                  className="rounded border-hairline"
                />
                <span className="truncate max-w-[180px]">{file.path}</span>
              </label>
            );
          })}
        </div>
      )}

      <div className="space-y-1.5">
        <input
          type="text"
          data-testid="review-commit-subject"
          value={subject}
          disabled={committing}
          onChange={(e) => setSubject(e.target.value)}
          placeholder={t("review.commitSubjectPlaceholder")}
          className="w-full h-8 rounded-lg border border-hairline bg-elevated px-2.5 text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/60 focus:outline-none"
        />
        <textarea
          rows={2}
          data-testid="review-commit-body"
          value={body}
          disabled={committing}
          onChange={(e) => setBody(e.target.value)}
          placeholder={t("review.commitBodyPlaceholder")}
          className="w-full rounded-lg border border-hairline bg-elevated px-2.5 py-1.5 text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/60 focus:outline-none resize-none"
        />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          data-testid="review-generate-commit-msg"
          disabled={busy || selectedPaths.length === 0}
          onClick={() => void handleGenerateMessage()}
        >
          {generating ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Sparkles className="h-3.5 w-3.5 text-accent-warm" />
          )}
          <span>{t("review.generateCommitMessage")}</span>
        </Button>

        <div className="flex items-center gap-1.5">
          <Button
            type="button"
            variant="accent"
            size="sm"
            data-testid="review-commit-button"
            disabled={busy || !subject.trim() || selectedPaths.length === 0}
            onClick={() => void handleCommit()}
          >
            {committing ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <GitCommitHorizontal className="h-3.5 w-3.5" />
            )}
            <span>
              {t("review.commitButton", { count: selectedPaths.length })}
            </span>
          </Button>

          <Button
            type="button"
            variant="outline"
            size="sm"
            data-testid="review-push-button"
            disabled={busy}
            onClick={() => void handlePush()}
          >
            {pushing ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Upload className="h-3.5 w-3.5" />
            )}
            <span>{t("review.pushButton")}</span>
          </Button>
        </div>
      </div>
    </div>
  );
}
