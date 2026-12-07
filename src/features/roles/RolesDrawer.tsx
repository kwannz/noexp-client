/**
 * 职责：内置与自定义智能体角色的浏览、复制定制、编辑与删除页面。
 * 边界与依赖：依赖 `@/ui/EntityDrawer`、`@/ui/primitives` 与 `./store`，严守 `features/` 零互引。
 * 核心不变量/约束：内置角色只读不可删，仅允许复制为新自定义角色；删除操作经确认弹窗兜底。
 */
import { useMemo, useRef, useState } from "react";
import { Bot, Copy, Pencil, Plus, Save, Search, Trash2 } from "lucide-react";
import type { AgentRoleInfo } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { ConfirmDeleteModal } from "@/ui/EntityDrawer";
import { EntityView } from "@/ui/EntityView";
import { Badge, Button } from "@/ui/primitives";
import { useRolesStore } from "@/features/roles/store";

const BUILTIN_TOOL_OPTIONS = ["ego_browser_run", "ssh_exec", "fetch_ref", "retrieve", "remember"] as const;
const BUILTIN_TOOL_SET = new Set<string>(BUILTIN_TOOL_OPTIONS);
const INPUT_CLS = "w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted";

function clampInt(raw: string, min: number, max: number, fallback: number): number {
  const parsed = Number.parseInt(raw.trim(), 10);
  if (!Number.isFinite(parsed)) return fallback;
  return Math.min(max, Math.max(min, parsed));
}

function tr(locale: string, en: string, zhCN: string, zhTW: string): string {
  if (locale === "zh-CN") return zhCN;
  if (locale === "zh-TW") return zhTW;
  return en;
}

export interface RolesDrawerProps {
  open: boolean;
  onClose: () => void;
  onNotice?: (message: string) => void;
}

export function RolesDrawer({ open, onClose, onNotice }: RolesDrawerProps) {
  const { t, locale } = useI18n();
  const { roles, loading, saving, error, load, saveCustomRole, deleteCustomRole } = useRolesStore();

  const [editId, setEditId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("");
  const [selectedTools, setSelectedTools] = useState<string[]>(["fetch_ref", "retrieve"]);
  const [extraToolsText, setExtraToolsText] = useState("");
  const [maxStepsText, setMaxStepsText] = useState("8");
  const [maxSecsText, setMaxSecsText] = useState("120");
  const [pendingDeleteId, setPendingDeleteId] = useState<string | null>(null);
  const [roleTab, setRoleTab] = useState<"all" | "custom" | "builtin">("all");
  const [query, setQuery] = useState("");
  const formSectionRef = useRef<HTMLElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);

  const matchesQuery = (r: AgentRoleInfo) => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return r.name.toLowerCase().includes(q) || r.description.toLowerCase().includes(q) || r.id.toLowerCase().includes(q);
  };
  const builtinRoles = useMemo(() => roles.filter((r) => r.isBuiltin && matchesQuery(r)), [roles, query]);
  const customRoles = useMemo(() => roles.filter((r) => !r.isBuiltin && matchesQuery(r)), [roles, query]);

  const resetForm = () => {
    setEditId(null);
    setName("");
    setDescription("");
    setSystemPrompt("");
    setSelectedTools(["fetch_ref", "retrieve"]);
    setExtraToolsText("");
    setMaxStepsText("8");
    setMaxSecsText("120");
  };

  const populateForm = (source: AgentRoleInfo, asCopy: boolean) => {
    setEditId(asCopy ? null : source.id);
    setName(asCopy ? `${source.name} Custom` : source.name);
    setDescription(source.description);
    setSystemPrompt(source.systemPrompt);
    setSelectedTools(source.allowedTools.filter((tool) => BUILTIN_TOOL_SET.has(tool)));
    setExtraToolsText(source.allowedTools.filter((tool) => !BUILTIN_TOOL_SET.has(tool)).join(", "));
    setMaxStepsText(String(source.maxToolSteps));
    setMaxSecsText(String(source.maxDurationSecs));
    requestAnimationFrame(() => {
      formSectionRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
      nameInputRef.current?.focus();
    });
  };

  const handleSave = async () => {
    const extras = extraToolsText.split(",").map((s) => s.trim()).filter(Boolean);
    const maxToolSteps = clampInt(maxStepsText, 1, 32, 8);
    const maxDurationSecs = clampInt(maxSecsText, 5, 600, 120);
    setMaxStepsText(String(maxToolSteps));
    setMaxSecsText(String(maxDurationSecs));
    const ok = await saveCustomRole({
      id: editId ?? "", name: name.trim(), description: description.trim(), systemPrompt: systemPrompt.trim(),
      allowedTools: Array.from(new Set([...selectedTools, ...extras])), maxToolSteps, maxDurationSecs, updatedAt: "",
    });
    if (ok) {
      resetForm();
      if (roleTab === "builtin") setRoleTab("all");
      onNotice?.(t("roles.saved"));
    }
  };

  const confirmDelete = async () => {
    if (!pendingDeleteId) return;
    const roleId = pendingDeleteId;
    setPendingDeleteId(null);
    if (await deleteCustomRole(roleId)) {
      if (editId === roleId) resetForm();
      onNotice?.(t("roles.deleted"));
    }
  };

  return (
    <EntityView open={open} onClose={onClose} title={t("roles.title")} subtitle={t("roles.subtitle")}
      loading={loading} error={error} onRefresh={() => void load()}>
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-hairline pb-2.5">
        <div role="tablist" aria-label={t("roles.title")} className="flex items-center gap-1">
          {([
            ["all", t("roles.tabAll")],
            ["custom", t("roles.tabCustom")],
            ["builtin", t("roles.tabBuiltin")],
          ] as const).map(([id, label]) => (
            <button key={id} type="button" role="tab" aria-selected={roleTab === id} onClick={() => setRoleTab(id)}
              className={roleTab === id
                ? "rounded-md bg-sidebar-active px-2.5 py-1 text-xs font-medium text-ink-primary"
                : "rounded-md px-2.5 py-1 text-xs font-medium text-ink-secondary hover:bg-subtle hover:text-ink-primary"}>
              {label}
            </button>
          ))}
        </div>
        <div className="relative w-full sm:w-56">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
          <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("roles.searchPlaceholder")}
            className="h-8 w-full rounded-lg border border-hairline bg-surface pl-8 pr-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none" />
        </div>
      </div>

      {(roleTab === "all" || roleTab === "builtin") && (
      <section className="space-y-2">
        <h3 className="text-[12.5px] font-semibold text-ink-primary flex items-center gap-1.5"><Bot className="h-3.5 w-3.5 text-accent-cool" />{t("roles.builtinSection")}</h3>
        <div className="space-y-2">
          {builtinRoles.map((role) => (
            <div key={role.id} className="rounded-xl border border-hairline bg-surface p-3 flex items-start justify-between gap-3">
              <div className="min-w-0 space-y-1">
                <div className="flex items-center gap-1.5 flex-wrap">
                  <span className="text-[12.5px] font-medium text-ink-primary">{role.name}</span>
                  <Badge variant="neutral" className="font-mono text-[10px]">{role.id}</Badge>
                  {role.templateVersion && <Badge variant="cool">{role.templateVersion}</Badge>}
                  <Badge variant="neutral">{role.maxToolSteps} steps · {role.maxDurationSecs}s</Badge>
                </div>
                <div className="flex flex-wrap gap-1">
                  {role.allowedTools.map((tool) => <span key={tool} className="px-1.5 py-0.5 rounded bg-canvas border border-hairline font-mono text-[10px] text-ink-secondary">{tool}</span>)}
                </div>
              </div>
              <Button size="xs" variant="outline" onClick={() => populateForm(role, true)}><Copy className="h-3 w-3" />{t("roles.copyToCustomize")}</Button>
            </div>
          ))}
        </div>
      </section>
      )}

      {(roleTab === "all" || roleTab === "custom") && (
      <section className="space-y-2">
        <h3 className="text-[12.5px] font-semibold text-ink-primary">{t("roles.customSection")}</h3>
        {customRoles.length === 0 ? <p className="text-[11.5px] text-ink-muted">{t("roles.noCustomRoles")}</p> : (
          <div className="space-y-2">
            {customRoles.map((role) => (
              <div key={role.id} className="rounded-xl border border-hairline bg-surface p-3 flex items-start justify-between gap-2">
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-1.5">
                    <button type="button" onClick={() => populateForm(role, false)} className="text-[12.5px] font-medium text-accent-cool hover:underline text-left">{role.name}</button>
                    <Badge variant="neutral">{role.maxToolSteps} steps · {role.maxDurationSecs}s</Badge>
                  </div>
                  <div className="flex flex-wrap gap-1">
                    {role.allowedTools.map((tool) => <span key={tool} className="px-1.5 py-0.5 rounded bg-canvas border border-hairline font-mono text-[10px] text-ink-secondary">{tool}</span>)}
                  </div>
                </div>
                <Button size="xs" variant="ghost" aria-label={t("common.delete")} onClick={() => setPendingDeleteId(role.id)}><Trash2 className="h-3 w-3 text-accent-rose" /></Button>
              </div>
            ))}
          </div>
        )}
      </section>
      )}

      <section ref={formSectionRef} className="space-y-2.5 rounded-xl border border-hairline bg-elevated/40 p-3.5">
        <h3 className="text-[12.5px] font-semibold text-ink-primary flex items-center gap-1.5">
          {editId !== null ? (
            <>
              <Pencil className="h-3.5 w-3.5 text-accent-cool" />
              {tr(locale, "Edit custom role", "编辑自定义角色", "編輯自訂角色")}
            </>
          ) : (
            <>
              <Plus className="h-3.5 w-3.5 text-accent-emerald" />
              {t("roles.newCustomRole")}
            </>
          )}
        </h3>
        <input ref={nameInputRef} value={name} onChange={(e) => setName(e.target.value)} placeholder={t("roles.nameLabel")} className={INPUT_CLS} />
        <input value={description} onChange={(e) => setDescription(e.target.value)} placeholder={t("roles.descLabel")} className={INPUT_CLS} />
        <textarea rows={4} value={systemPrompt} onChange={(e) => setSystemPrompt(e.target.value)} placeholder={t("roles.promptLabel")}
          className="w-full p-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted resize-y" />
        <div className="space-y-1.5">
          <div className="text-[11.5px] font-medium text-ink-secondary">{t("roles.toolsLabel")}</div>
          <div className="flex flex-wrap gap-1.5">
            {BUILTIN_TOOL_OPTIONS.map((tool) => {
              const active = selectedTools.includes(tool);
              return (
                <button key={tool} type="button"
                  onClick={() => setSelectedTools((prev) => (prev.includes(tool) ? prev.filter((i) => i !== tool) : [...prev, tool]))}
                  className={active
                    ? "px-2 py-1 rounded-md border border-accent-emerald/50 bg-[var(--accent-emerald-soft)] font-mono text-[11px] text-ink-primary"
                    : "px-2 py-1 rounded-md border border-hairline bg-canvas font-mono text-[11px] text-ink-muted"}>
                  {tool}
                </button>
              );
            })}
          </div>
          <input value={extraToolsText} onChange={(e) => setExtraToolsText(e.target.value)} placeholder={t("roles.extraToolsPlaceholder")} className={`${INPUT_CLS} font-mono`} />
        </div>
        <div className="grid grid-cols-2 gap-2 text-[11.5px] text-ink-secondary">
          <label className="space-y-1">
            <span>{t("roles.maxStepsLabel")}</span>
            <input
              type="number"
              min={1}
              max={32}
              value={maxStepsText}
              onChange={(e) => setMaxStepsText(e.target.value)}
              onBlur={() => setMaxStepsText(String(clampInt(maxStepsText, 1, 32, 8)))}
              className={`${INPUT_CLS} font-mono`}
            />
          </label>
          <label className="space-y-1">
            <span>{t("roles.maxDurationLabel")}</span>
            <input
              type="number"
              min={5}
              max={600}
              value={maxSecsText}
              onChange={(e) => setMaxSecsText(e.target.value)}
              onBlur={() => setMaxSecsText(String(clampInt(maxSecsText, 5, 600, 120)))}
              className={`${INPUT_CLS} font-mono`}
            />
          </label>
        </div>
        <div className="flex justify-end gap-2">
          {editId !== null && (
            <Button size="sm" variant="ghost" disabled={saving} onClick={resetForm}>
              {t("common.cancel")}
            </Button>
          )}
          <Button size="sm" variant="accent" disabled={loading || saving || !name.trim() || !systemPrompt.trim()} onClick={() => void handleSave()}>
            <Save className="h-3.5 w-3.5" />{t("roles.saveRole")}
          </Button>
        </div>
      </section>

      <ConfirmDeleteModal open={pendingDeleteId !== null} title={t("common.delete")} busy={saving}
        onCancel={() => setPendingDeleteId(null)} onConfirm={() => void confirmDelete()} />
    </EntityView>
  );
}
