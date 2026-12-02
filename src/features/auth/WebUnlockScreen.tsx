import { useCallback, useRef, useState } from "react";
import {
  AlertTriangle,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  RotateCcw,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { describeAppError, extractErrorMessage } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import {
  exchangeWebAccessCode,
  extractBootstrapTokenFromUrl,
  type AuthRequiredNotice,
} from "@/core/transport/httpShell";
import { isImeComposing } from "@/ui/ime";
import { BrandMark } from "@/ui/BrandMark";
import { Badge, Button } from "@/ui/primitives";

export interface WebUnlockScreenProps {
  open: boolean;
  notice?: AuthRequiredNotice | null;
  onUnlocked: (csrfToken: string) => void;
  /** Optional custom exchange handler (defaults to httpShell.exchangeWebAccessCode). */
  exchangeCode?: (token: string) => Promise<string>;
}

export function WebUnlockScreen({
  open,
  notice = null,
  onUnlocked,
  exchangeCode = exchangeWebAccessCode,
}: WebUnlockScreenProps) {
  const { t: tg } = useI18n();
  const [code, setCode] = useState("");
  const [showCode, setShowCode] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const handleSubmit = useCallback(async () => {
    const trimmed = code.trim();
    if (!trimmed) {
      setError(tg("auth.emptyCodeError"));
      inputRef.current?.focus();
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      // UX-UNLOCK-01: accept the whole one-time link printed by the server as well as the code.
      const csrf = await exchangeCode(extractBootstrapTokenFromUrl(trimmed).token ?? trimmed);
      setCode("");
      onUnlocked(csrf);
    } catch (err) {
      const raw = extractErrorMessage(err);
      if (/invalid|expired|unauthorized|access code|bootstrap token|401/i.test(raw)) {
        setError(tg("auth.invalidCodeError"));
      } else {
        setError(describeAppError(err, tg).summary);
      }
    } finally {
      setSubmitting(false);
    }
  }, [code, exchangeCode, onUnlocked, tg]);

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="web-unlock-title"
      data-testid="web-unlock-screen"
      className="fixed inset-0 z-50 flex items-center justify-center bg-canvas/90 backdrop-blur-sm p-4"
    >
      <div className="w-full max-w-[440px] rounded-2xl border border-hairline bg-surface p-6 shadow-popover animate-surface-enter">
        <div className="flex items-start gap-3">
          <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-hairline bg-elevated">
            <BrandMark size={20} />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h2
                id="web-unlock-title"
                className="text-[16px] font-semibold text-ink-primary"
              >
                {tg("auth.unlockTitle")}
              </h2>
              <Badge variant="cool">Web</Badge>
            </div>
            <p className="mt-1 text-[12.5px] leading-relaxed text-ink-secondary">
              {tg("auth.unlockSubtitle")}
            </p>
          </div>
        </div>

        {notice && (
          <div className="mt-4 flex items-center gap-2 rounded-xl border border-accent-warm/35 bg-[var(--accent-warm-soft)] px-3 py-2 text-[11.5px] text-accent-warm">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            <span>
              {tg("auth.sessionExpiredNote", { code: notice.code || "SRV-401" })}
            </span>
          </div>
        )}

        <div className="mt-4 rounded-xl border border-hairline bg-subtle/50 p-3 text-[12px]">
          <div className="flex items-center gap-1.5 font-medium text-ink-primary">
            <Terminal className="h-3.5 w-3.5 text-accent-cool" />
            <span>{tg("auth.terminalHintTitle")}</span>
          </div>
          <p className="mt-1 leading-relaxed text-ink-secondary">
            {tg("auth.terminalHintBody")}
          </p>
        </div>

        <div className="mt-4 space-y-2">
          <label
            htmlFor="web-unlock-code-input"
            className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary"
          >
            <KeyRound className="h-3.5 w-3.5 text-ink-muted" />
            <span>{tg("auth.codeLabel")}</span>
          </label>
          <div className="relative flex items-center">
            <input
              ref={inputRef}
              id="web-unlock-code-input"
              type={showCode ? "text" : "password"}
              value={code}
              autoComplete="off"
              spellCheck={false}
              disabled={submitting}
              placeholder={tg("auth.codePlaceholder")}
              onChange={(e) => {
                setCode(e.target.value);
                if (error) setError(null);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !isImeComposing(e)) {
                  e.preventDefault();
                  void handleSubmit();
                }
              }}
              className="h-9 w-full rounded-xl border border-hairline bg-elevated pl-3 pr-9 font-mono text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none disabled:opacity-50"
            />
            <button
              type="button"
              onClick={() => setShowCode((v) => !v)}
              aria-label={showCode ? tg("auth.hideCode") : tg("auth.showCode")}
              className="absolute right-2 rounded-md p-1 text-ink-muted hover:text-ink-primary transition-colors"
            >
              {showCode ? (
                <EyeOff className="h-3.5 w-3.5" />
              ) : (
                <Eye className="h-3.5 w-3.5" />
              )}
            </button>
          </div>
        </div>

        {error && (
          <div
            role="alert"
            className="mt-3 flex items-start justify-between gap-2 rounded-xl border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose"
          >
            <div className="flex items-start gap-2 min-w-0">
              <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
              <span className="break-words">{error}</span>
            </div>
            <button
              type="button"
              onClick={() => void handleSubmit()}
              disabled={submitting || !code.trim()}
              className="inline-flex shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] font-medium hover:bg-surface/40 disabled:opacity-40"
            >
              <RotateCcw className="h-3 w-3" />
              {tg("auth.retryButton")}
            </button>
          </div>
        )}

        <div className="mt-5 flex items-center justify-between gap-3">
          <div className="flex items-center gap-1.5 text-[11px] text-ink-muted">
            <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
            <span>{tg("auth.localOnlyNote")}</span>
          </div>
          <Button
            variant="accent"
            size="md"
            disabled={submitting || !code.trim()}
            onClick={() => void handleSubmit()}
            className="shrink-0"
          >
            {submitting ? (
              <>
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                <span>{tg("auth.unlocking")}</span>
              </>
            ) : (
              <span>{tg("auth.unlockButton")}</span>
            )}
          </Button>
        </div>
      </div>
    </div>
  );
}
