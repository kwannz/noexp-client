import { Check, Loader2, ShieldAlert, ShieldCheck, Terminal } from "lucide-react";
import type { WorkspaceHookSummary } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { Badge, Button } from "@/ui/primitives";
import { useReviewStore } from "./store";

export function ReviewHooks({ conversationId, hooks, onApproved }: {
  conversationId: string | null;
  hooks: WorkspaceHookSummary[];
  onApproved: () => void;
}) {
  const { t } = useI18n();
  const mutating = useReviewStore((s) => s.mutating);
  const approveHooks = useReviewStore((s) => s.approveHooks);
  const pendingHookSha = hooks.find((h) => !h.trusted && !h.approved && Boolean(h.configSha256))?.configSha256 ?? null;
  return (
          <div data-testid="workspace-hooks-section" className="space-y-3">
            {pendingHookSha && (
              <div data-testid="workspace-hooks-approval-banner" className="rounded-xl border border-accent-warm/40 bg-[var(--accent-warm-soft)] p-3 space-y-2">
                <div className="flex items-start gap-2 text-[12px] text-ink-primary">
                  <ShieldAlert className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
                  <div className="min-w-0 space-y-1">
                    <div className="font-medium">{t("workspace.hooksPendingTitle")}</div>
                    <div className="text-[11px] text-ink-secondary">{t("workspace.hooksPendingDesc")}</div>
                    <div className="font-mono text-[10.5px] text-ink-muted break-all">sha256:{pendingHookSha}</div>
                  </div>
                </div>
                <div className="flex justify-end">
                  <Button type="button" variant="accent" size="xs" data-testid="workspace-hooks-approve-button" disabled={!conversationId || mutating}
                    onClick={() => {
                      if (!conversationId) return;
                      void approveHooks(conversationId, pendingHookSha).then((ok) => { if (ok) onApproved(); });
                    }}>
                    {mutating ? <Loader2 className="h-3 w-3 animate-spin" /> : <Check className="h-3 w-3" />}
                    <span>{t("workspace.hooksApproveButton")}</span>
                  </Button>
                </div>
              </div>
            )}

            {hooks.length === 0 ? (
              <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center text-[12.5px] text-ink-muted">{t("workspace.hooksEmpty")}</div>
            ) : (
              <div className="space-y-2">
                {hooks.map((hook, idx) => (
                  <div key={`${hook.source}-${hook.event}-${idx}`} data-testid={`workspace-hook-item-${idx}`} className="rounded-xl border border-hairline bg-elevated/50 p-3 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Badge variant="cool" className="font-mono">{hook.event}</Badge>
                      <Badge variant={hook.trusted || hook.approved ? "emerald" : "warm"}>
                        {hook.trusted || hook.approved ? <ShieldCheck className="h-3 w-3" /> : <ShieldAlert className="h-3 w-3" />}
                        <span>{t(hook.trusted ? "workspace.hooksSourceGlobal" : hook.approved ? "workspace.hooksApprovedBadge" : "workspace.hooksUnapprovedBadge")}</span>
                      </Badge>
                      {hook.glob && <Badge variant="neutral" className="font-mono">{hook.glob}</Badge>}
                      <span className="ml-auto font-mono text-[11px] text-ink-muted">{hook.timeoutSecs}s</span>
                    </div>
                    <div className="flex items-center gap-1.5 rounded-lg bg-canvas px-2.5 py-1.5 font-mono text-[11.5px] text-ink-primary break-all">
                      <Terminal className="h-3 w-3 text-ink-muted shrink-0" /><span>{hook.command}</span>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
  );
}
