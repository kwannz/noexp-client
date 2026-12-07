/**
 * 职责：三层安全规则管理抽屉（固定基线层、默认规则例外层、用户 Ask/Deny 规则层）。
 * 边界与依赖：依赖 `@/ui/EntityDrawer`、`@/ui/primitives` 与 `./store`，零 `features/` 跨模块引用。
 * 核心不变量/约束：用户规则仅允许 `ask` 或 `deny`（严禁出现 `allow` 动作），所有下拉值经显式守卫收窄、零 `as` 断言。
 */
import { useState } from "react";
import { Lock, Plus, RotateCcw, Shield, ShieldAlert, Trash2 } from "lucide-react";
import type { UserRuleAction } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { ConfirmDeleteModal, EntityDrawer } from "@/ui/EntityDrawer";
import { Badge, Button, Select } from "@/ui/primitives";
import { useRulesStore } from "@/features/rules/store";

type RuleTarget = "all" | "browser" | "ssh" | "plugin";
const RULE_TARGETS: readonly RuleTarget[] = ["all", "browser", "ssh", "plugin"];
const isRuleTarget = (val: string): val is RuleTarget => val === "all" || val === "browser" || val === "ssh" || val === "plugin";
const isUserRuleAction = (val: string): val is UserRuleAction => val === "ask" || val === "deny";
const INPUT_CLS = "h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted";

export interface RulesDrawerProps {
  open: boolean;
  onClose: () => void;
  onNotice?: (message: string) => void;
  embedded?: boolean;
}

export function RulesDrawer({ open, onClose, onNotice, embedded = false }: RulesDrawerProps) {
  const { t } = useI18n();
  const { snapshot, loading, saving, error, load, saveUserRule, deleteUserRule, saveException, deleteException, resetAll } = useRulesStore();

  const [exRuleId, setExRuleId] = useState("");
  const [exScope, setExScope] = useState("");
  const [exNote, setExNote] = useState("");
  const [ruleName, setRuleName] = useState("");
  const [ruleTarget, setRuleTarget] = useState<RuleTarget>("all");
  const [rulePattern, setRulePattern] = useState("");
  const [ruleAction, setRuleAction] = useState<UserRuleAction>("ask");
  const [pendingDelete, setPendingDelete] = useState<{ kind: "exception" | "rule"; id: string; label: string } | null>(null);

  const handleAddException = async () => {
    const selectedRule = exRuleId || snapshot?.defaultRules[0]?.id || "";
    if (!selectedRule || !exScope.trim()) return;
    if (await saveException({ id: "", ruleId: selectedRule, scope: exScope.trim(), note: exNote.trim(), createdAt: "" })) {
      setExScope(""); setExNote(""); onNotice?.(t("rules.exceptionSaved"));
    }
  };

  const handleAddRule = async () => {
    if (!ruleName.trim() || !rulePattern.trim()) return;
    const ok = await saveUserRule({
      id: "", name: ruleName.trim(), target: ruleTarget, pattern: rulePattern.trim(),
      action: ruleAction, enabled: true, updatedAt: "",
    });
    if (ok) { setRuleName(""); setRulePattern(""); onNotice?.(t("rules.saved")); }
  };

  const busy = loading || saving;
  const hasDefaultRules = (snapshot?.defaultRules.length ?? 0) > 0;

  return (
    <EntityDrawer open={open} onClose={onClose} title={t("rules.title")} subtitle={t("rules.subtitle")}
      widthClass="w-full sm:w-[540px]" embedded={embedded} loading={loading} error={error} onRefresh={() => void load()}>
      <section className="space-y-2 rounded-xl border border-hairline bg-elevated/40 p-3.5">
        <div className="flex items-center justify-between gap-2">
          <h3 className="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-primary"><Lock className="h-3.5 w-3.5 text-accent-rose" />{t("rules.fixedSection")}</h3>
          {snapshot !== null && <Badge variant="danger">{snapshot.fixedRules.length}</Badge>}
        </div>
        <p className="text-[11.5px] text-ink-muted">{t("rules.fixedHint")}</p>
        <div className="flex flex-wrap gap-1.5">
          {(snapshot?.fixedRules ?? []).map((r) => <Badge key={r.id} variant="neutral" className="font-mono text-[10.5px]">{r.id}</Badge>)}
        </div>
      </section>

      <section className="space-y-2.5 rounded-xl border border-hairline bg-elevated/40 p-3.5">
        <h3 className="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-primary"><Shield className="h-3.5 w-3.5 text-accent-cool" />{t("rules.defaultSection")}</h3>
        <div className="grid grid-cols-1 gap-2">
          <Select wrapperClassName="flex w-full" value={exRuleId || snapshot?.defaultRules[0]?.id || ""} disabled={busy || !hasDefaultRules} onChange={(e) => setExRuleId(e.target.value)} className="bg-canvas">
            {!hasDefaultRules && <option value="">{loading ? t("common.loading") : "—"}</option>}
            {(snapshot?.defaultRules ?? []).map((r) => <option key={r.id} value={r.id}>{r.id}</option>)}
          </Select>
          <input value={exScope} onChange={(e) => setExScope(e.target.value)} placeholder={t("rules.exceptionScopePlaceholder")} className={`${INPUT_CLS} font-mono`} />
          <div className="flex items-center gap-2">
            <input value={exNote} onChange={(e) => setExNote(e.target.value)} placeholder={t("rules.exceptionNotePlaceholder")} className={`flex-1 ${INPUT_CLS}`} />
            <Button size="xs" variant="outline" disabled={busy || !hasDefaultRules || !exScope.trim()} onClick={() => void handleAddException()}>
              <Plus className="h-3 w-3" />{t("rules.addException")}
            </Button>
          </div>
        </div>
        {snapshot === null ? (loading ? <p role="status" className="text-[11.5px] text-ink-muted">{t("common.loading")}</p> : null) : snapshot.exceptions.length === 0 ? <p className="text-[11.5px] text-ink-muted">{t("rules.noExceptions")}</p> : (
          <ul className="space-y-1.5">
            {snapshot.exceptions.map((ex) => (
              <li key={ex.id} className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-canvas px-2.5 py-1.5 text-[11.5px]">
                <div className="min-w-0">
                  <div className="font-mono text-ink-primary truncate">{ex.ruleId} → {ex.scope}</div>
                  {ex.note && <div className="text-ink-muted truncate">{ex.note}</div>}
                </div>
                <Button size="xs" variant="ghost" onClick={() => setPendingDelete({ kind: "exception", id: ex.id, label: `${ex.ruleId} → ${ex.scope}` })}><Trash2 className="h-3 w-3 text-accent-rose" /></Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="space-y-2.5 rounded-xl border border-hairline bg-elevated/40 p-3.5">
        <h3 className="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-primary"><ShieldAlert className="h-3.5 w-3.5 text-accent-warm" />{t("rules.userSection")}</h3>
        <p className="text-[11.5px] text-ink-muted">{t("rules.userHint")}</p>
        <div className="grid grid-cols-1 gap-2">
          <input value={ruleName} onChange={(e) => setRuleName(e.target.value)} placeholder={t("rules.ruleNamePlaceholder")} className={INPUT_CLS} />
          <input value={rulePattern} onChange={(e) => setRulePattern(e.target.value)} placeholder={t("rules.rulePatternPlaceholder")} className={`${INPUT_CLS} font-mono`} />
          <div className="flex items-center gap-2 flex-wrap">
            <Select value={ruleTarget} onChange={(e) => { if (isRuleTarget(e.target.value)) setRuleTarget(e.target.value); }} className="bg-canvas">
              {RULE_TARGETS.map((tgt) => <option key={tgt} value={tgt}>{t(`rules.target.${tgt}`)}</option>)}
            </Select>
            <Select value={ruleAction} onChange={(e) => { if (isUserRuleAction(e.target.value)) setRuleAction(e.target.value); }} className="bg-canvas">
              <option value="ask">{t("rules.action.ask")}</option>
              <option value="deny">{t("rules.action.deny")}</option>
            </Select>
            <Button size="xs" variant="accent" disabled={busy || !ruleName.trim() || !rulePattern.trim()} onClick={() => void handleAddRule()}>
              <Plus className="h-3 w-3" />{t("rules.addRule")}
            </Button>
          </div>
        </div>
        {snapshot === null ? (loading ? <p role="status" className="text-[11.5px] text-ink-muted">{t("common.loading")}</p> : null) : snapshot.userRules.length === 0 ? <p className="text-[11.5px] text-ink-muted">{t("rules.noUserRules")}</p> : (
          <ul className="space-y-1.5">
            {snapshot.userRules.map((r) => (
              <li key={r.id} className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-canvas px-2.5 py-1.5 text-[11.5px]">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="font-medium text-ink-primary truncate">{r.name}</span>
                    <Badge variant={r.action === "deny" ? "danger" : "warm"}>{t(`rules.action.${r.action}`)}</Badge>
                    <Badge variant="neutral">{r.target}</Badge>
                  </div>
                  <div className="font-mono text-[11px] text-ink-muted truncate">{r.pattern}</div>
                </div>
                <Button size="xs" variant="ghost" onClick={() => setPendingDelete({ kind: "rule", id: r.id, label: r.name })}><Trash2 className="h-3 w-3 text-accent-rose" /></Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <div className="pt-2 flex items-center justify-start border-t border-hairline">
        <Button size="sm" variant="outline" disabled={busy} onClick={() => void resetAll().then((ok) => { if (ok) onNotice?.(t("rules.resetDone")); })}>
          <RotateCcw className="h-3.5 w-3.5" />{t("rules.resetDefaults")}
        </Button>
      </div>

      <ConfirmDeleteModal
        open={pendingDelete !== null}
        title={t("common.delete")}
        description={pendingDelete?.label}
        busy={saving}
        onCancel={() => setPendingDelete(null)}
        onConfirm={() => {
          const target = pendingDelete;
          if (!target) return;
          const run = target.kind === "exception" ? deleteException(target.id) : deleteUserRule(target.id);
          void run.finally(() => setPendingDelete(null));
        }}
      />
    </EntityDrawer>
  );
}
