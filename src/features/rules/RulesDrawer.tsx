import { useEffect, useState } from "react";
import {
  AlertCircle,
  Lock,
  Plus,
  RotateCcw,
  Shield,
  ShieldAlert,
  Trash2,
} from "lucide-react";
import type { UserRuleAction } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Badge, Button, Drawer } from "@/ui/primitives";
import { useRulesStore } from "@/features/rules/store";

export interface RulesDrawerProps {
  open: boolean;
  onClose: () => void;
  onNotice?: (message: string) => void;
}

export function RulesDrawer({ open, onClose, onNotice }: RulesDrawerProps) {
  const { t } = useI18n();
  const {
    snapshot,
    loading,
    error,
    load,
    saveUserRule,
    deleteUserRule,
    saveException,
    deleteException,
    resetAll,
  } = useRulesStore();

  const [exRuleId, setExRuleId] = useState("");
  const [exScope, setExScope] = useState("");
  const [exNote, setExNote] = useState("");

  const [ruleName, setRuleName] = useState("");
  const [ruleTarget, setRuleTarget] = useState<"all" | "browser" | "ssh" | "plugin">("all");
  const [rulePattern, setRulePattern] = useState("");
  const [ruleAction, setRuleAction] = useState<UserRuleAction>("ask");

  useEffect(() => {
    if (open) {
      void load();
    }
  }, [open, load]);

  const handleAddException = async () => {
    const selectedRule = exRuleId || snapshot?.defaultRules[0]?.id || "";
    if (!selectedRule || !exScope.trim()) return;
    const ok = await saveException({
      id: "",
      ruleId: selectedRule,
      scope: exScope.trim(),
      note: exNote.trim(),
      createdAt: "",
    });
    if (ok) {
      setExScope("");
      setExNote("");
      onNotice?.(t("rules.exceptionSaved"));
    }
  };

  const handleAddRule = async () => {
    if (!ruleName.trim() || !rulePattern.trim()) return;
    const ok = await saveUserRule({
      id: "",
      name: ruleName.trim(),
      target: ruleTarget,
      pattern: rulePattern.trim(),
      action: ruleAction,
      enabled: true,
      updatedAt: "",
    });
    if (ok) {
      setRuleName("");
      setRulePattern("");
      onNotice?.(t("rules.saved"));
    }
  };

  const handleReset = async () => {
    if (await resetAll()) {
      onNotice?.(t("rules.resetDone"));
    }
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("rules.title")}
      subtitle={t("rules.subtitle")}
      widthClass="w-full sm:w-[540px]"
    >
      <div className="space-y-5">
        {error != null && (
          <div className="rounded-xl border border-accent-rose/40 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose flex items-start gap-2">
            <AlertCircle className="h-4 w-4 shrink-0 mt-0.5" />
            <span className="break-words">{describeErrorSummary(error, t)}</span>
          </div>
        )}

        {/* Layer 1: Fixed read-only safeguards */}
        <section className="space-y-2 rounded-xl border border-hairline bg-elevated/40 p-3.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-primary">
              <Lock className="h-3.5 w-3.5 text-accent-rose" />
              {t("rules.fixedSection")}
            </h3>
            {snapshot !== null && (
              <Badge variant="danger">{snapshot.fixedRules.length}</Badge>
            )}
          </div>
          <p className="text-[11.5px] text-ink-muted">{t("rules.fixedHint")}</p>
          <div className="flex flex-wrap gap-1.5">
            {(snapshot?.fixedRules ?? []).map((r) => (
              <Badge key={r.id} variant="neutral" className="font-mono text-[10.5px]">
                {r.id}
              </Badge>
            ))}
          </div>
        </section>

        {/* Layer 2: Default rules + scoped exceptions */}
        <section className="space-y-2.5 rounded-xl border border-hairline bg-elevated/40 p-3.5">
          <h3 className="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-primary">
            <Shield className="h-3.5 w-3.5 text-accent-cool" />
            {t("rules.defaultSection")}
          </h3>
          <div className="grid grid-cols-1 gap-2">
            <select
              value={exRuleId || snapshot?.defaultRules[0]?.id || ""}
              onChange={(e) => setExRuleId(e.target.value)}
              className="h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary"
            >
              {(snapshot?.defaultRules ?? []).map((r) => (
                <option key={r.id} value={r.id} className="bg-surface">
                  {r.id}
                </option>
              ))}
            </select>
            <input
              value={exScope}
              onChange={(e) => setExScope(e.target.value)}
              placeholder={t("rules.exceptionScopePlaceholder")}
              className="h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] font-mono text-ink-primary placeholder:text-ink-muted"
            />
            <div className="flex items-center gap-2">
              <input
                value={exNote}
                onChange={(e) => setExNote(e.target.value)}
                placeholder={t("rules.exceptionNotePlaceholder")}
                className="flex-1 h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted"
              />
              <Button
                size="xs"
                variant="outline"
                disabled={loading || !exScope.trim()}
                onClick={() => void handleAddException()}
              >
                <Plus className="h-3 w-3" />
                {t("rules.addException")}
              </Button>
            </div>
          </div>

          {snapshot === null ? (
            loading ? (
              <p role="status" className="text-[11.5px] text-ink-muted">
                {t("common.loading")}
              </p>
            ) : null
          ) : snapshot.exceptions.length === 0 ? (
            <p className="text-[11.5px] text-ink-muted">{t("rules.noExceptions")}</p>
          ) : (
            <ul className="space-y-1.5">
              {snapshot.exceptions.map((ex) => (
                <li
                  key={ex.id}
                  className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-canvas px-2.5 py-1.5 text-[11.5px]"
                >
                  <div className="min-w-0">
                    <div className="font-mono text-ink-primary truncate">
                      {ex.ruleId} → {ex.scope}
                    </div>
                    {ex.note && (
                      <div className="text-ink-muted truncate">{ex.note}</div>
                    )}
                  </div>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void deleteException(ex.id)}
                  >
                    <Trash2 className="h-3 w-3 text-accent-rose" />
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </section>

        {/* Layer 3: User-authored Ask / Deny rules (no Allow action exists) */}
        <section className="space-y-2.5 rounded-xl border border-hairline bg-elevated/40 p-3.5">
          <h3 className="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-primary">
            <ShieldAlert className="h-3.5 w-3.5 text-accent-warm" />
            {t("rules.userSection")}
          </h3>
          <p className="text-[11.5px] text-ink-muted">{t("rules.userHint")}</p>

          <div className="grid grid-cols-1 gap-2">
            <input
              value={ruleName}
              onChange={(e) => setRuleName(e.target.value)}
              placeholder={t("rules.ruleNamePlaceholder")}
              className="h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted"
            />
            <input
              value={rulePattern}
              onChange={(e) => setRulePattern(e.target.value)}
              placeholder={t("rules.rulePatternPlaceholder")}
              className="h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] font-mono text-ink-primary placeholder:text-ink-muted"
            />
            <div className="flex items-center gap-2 flex-wrap">
              <select
                value={ruleTarget}
                onChange={(e) =>
                  setRuleTarget(
                    e.target.value as "all" | "browser" | "ssh" | "plugin",
                  )
                }
                className="h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary"
              >
                <option value="all" className="bg-surface">{t("rules.target.all")}</option>
                <option value="browser" className="bg-surface">{t("rules.target.browser")}</option>
                <option value="ssh" className="bg-surface">{t("rules.target.ssh")}</option>
                <option value="plugin" className="bg-surface">{t("rules.target.plugin")}</option>
              </select>
              <select
                value={ruleAction}
                onChange={(e) => setRuleAction(e.target.value as UserRuleAction)}
                className="h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary"
              >
                <option value="ask" className="bg-surface">{t("rules.action.ask")}</option>
                <option value="deny" className="bg-surface">{t("rules.action.deny")}</option>
              </select>
              <Button
                size="xs"
                variant="accent"
                disabled={loading || !ruleName.trim() || !rulePattern.trim()}
                onClick={() => void handleAddRule()}
              >
                <Plus className="h-3 w-3" />
                {t("rules.addRule")}
              </Button>
            </div>
          </div>

          {snapshot === null ? (
            loading ? (
              <p role="status" className="text-[11.5px] text-ink-muted">
                {t("common.loading")}
              </p>
            ) : null
          ) : snapshot.userRules.length === 0 ? (
            <p className="text-[11.5px] text-ink-muted">{t("rules.noUserRules")}</p>
          ) : (
            <ul className="space-y-1.5">
              {snapshot.userRules.map((r) => (
                <li
                  key={r.id}
                  className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-canvas px-2.5 py-1.5 text-[11.5px]"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="font-medium text-ink-primary truncate">
                        {r.name}
                      </span>
                      <Badge variant={r.action === "deny" ? "danger" : "warm"}>
                        {r.action === "deny"
                          ? t("rules.action.deny")
                          : t("rules.action.ask")}
                      </Badge>
                      <Badge variant="neutral">{r.target}</Badge>
                    </div>
                    <div className="font-mono text-[11px] text-ink-muted truncate">
                      {r.pattern}
                    </div>
                  </div>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void deleteUserRule(r.id)}
                  >
                    <Trash2 className="h-3 w-3 text-accent-rose" />
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </section>

        <div className="pt-2 flex items-center justify-between border-t border-hairline">
          <Button
            size="sm"
            variant="outline"
            disabled={loading}
            onClick={() => void handleReset()}
          >
            <RotateCcw className="h-3.5 w-3.5" />
            {t("rules.resetDefaults")}
          </Button>
          <Button size="sm" variant="ghost" onClick={onClose}>
            {t("common.close")}
          </Button>
        </div>
      </div>
    </Drawer>
  );
}
