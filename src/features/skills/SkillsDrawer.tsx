/**
 * 职责：CREAO 1:1 双栏主从式技能库管理页面（三语内置模板、进入自动选中首项、幂等安装判重、模板隐藏与恢复、木炭黑主 CTA、编辑与确认删除）。
 * 边界与依赖：复用 `@/ui/EntityDrawer`、`@/ui/EntityView`，数据源自 `@/core/skillsCatalog`、`./store` 与 `./skillTemplates`，零跨 `features/` 依赖。
 * 核心不变量/约束：零 `as` 类型断言；内置模板不写入初始 SQLite，安装后才持久化且同模板绝不重复创建副本。
 */
import { useEffect, useMemo, useState } from "react";
import { BookOpen, Check, Copy, Download, Eye, EyeOff, FileText, ListChecks, Pencil, Play, Plus, RotateCcw, Search, Sparkles, Trash2, Upload } from "lucide-react";
import type { Skill, SystemSkillContent, SystemSkillSummary } from "@/core/bindings";
import { SPECIALIST_ROLE_IDS } from "@/core/delegateRoles";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { filterAndSortSystemSkills, normalizeEntityTag, sanitizeSkillSlug } from "@/core/skillHelpers";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { useSystemSkillsCatalog } from "@/core/systemSkillsCatalog";
import { triggerTextDownload } from "@/ui/download";
import { ConfirmDeleteModal, TagListInput } from "@/ui/EntityDrawer";
import { EntityView } from "@/ui/EntityView";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Select } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  collectAllSkillTags, createBlankSkillDraft, duplicateSkillAsCustom,
  EDITABLE_SKILL_CATEGORIES, exportSkillsToJson, exportSkillsToMarkdown,
  filterSkills, isSkillCategory, SKILL_CATEGORIES, validateSkillDraft,
} from "@/features/skills/skillLogic";
import {
  findInstalledSkillForTemplate, getStarterSkillTemplates, STARTER_SKILL_TEMPLATES,
  templateToSkill, type SkillTemplate,
} from "@/features/skills/skillTemplates";
import { useSkillsStore } from "@/features/skills/store";
import {
  CHARCOAL_XS,
  forkSystemSkillDraft,
  SystemSkillDetail,
  SystemSkillsControlBar,
} from "@/features/skills/SystemSkillDetail";

export interface SkillsDrawerProps {
  open: boolean;
  onClose: () => void;
  activeSkillId?: string | null;
  onApplySkill?: (skill: Skill) => void;
  onUseSystemSkill?: (slashCommand: string) => void;
}

type SourceTab = "all" | "mine" | "templates" | "system";
type SelectedItem =
  | { kind: "skill"; id: string }
  | { kind: "template"; id: string }
  | { kind: "system"; id: string }
  | null;

const HIDDEN_TEMPLATES_KEY = "noexp-hidden-starter-templates";
const INPUT = "h-8 w-full rounded-lg border border-[#e5e2dc] dark:border-hairline bg-canvas px-2.5 text-xs text-ink-primary focus:border-strong focus:outline-none";
const CHARCOAL_SM = cn(
  "inline-flex items-center justify-center gap-1.5 h-7 px-3 rounded-md bg-[#1f1f1f] text-white text-xs font-medium hover:bg-[#333333] active:scale-[0.98] duration-fast disabled:pointer-events-none disabled:opacity-45 select-none dark:bg-primary dark:text-primary-ink",
  PRESS_TRANSITION,
);

function readHiddenTemplateIds(): string[] {
  try {
    if (typeof localStorage === "undefined") return [];
    const raw = localStorage.getItem(HIDDEN_TEMPLATES_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((item): item is string => typeof item === "string" && item.length > 0);
  } catch {
    return [];
  }
}

function writeHiddenTemplateIds(ids: readonly string[]): void {
  try {
    if (typeof localStorage !== "undefined") {
      localStorage.setItem(HIDDEN_TEMPLATES_KEY, JSON.stringify(ids));
    }
  } catch (err) {
    logWarn("skills", "hidden_templates_save_failed", err);
  }
}

function tr(locale: string, en: string, zhCN: string, zhTW: string): string {
  if (locale === "zh-CN") return zhCN;
  if (locale === "zh-TW") return zhTW;
  return en;
}

function localizeSkillValidationError(locale: string, err: string): string {
  if (err === "Skill title is required") {
    return tr(locale, err, "请输入技能标题", "請輸入技能標題");
  }
  if (err === "System instructions are required") {
    return tr(locale, err, "请输入系统指令", "請輸入系統指令");
  }
  return err;
}

export function SkillsDrawer({ open, onClose, activeSkillId = null, onApplySkill, onUseSystemSkill }: SkillsDrawerProps) {
  const { t, locale } = useI18n();
  const skills = useSkillsCatalog((s) => s.skills);
  const sys = useSystemSkillsCatalog();
  const {
    loading, saving, error, notice, categoryFilter, tagFilter, searchQuery,
    clearFeedback, setCategoryFilter, setTagFilter, setSearchQuery,
    refresh, saveSkill, deleteSkill, importFromText,
  } = useSkillsStore();

  const [sourceTab, setSourceTab] = useState<SourceTab>("all");
  const [selected, setSelected] = useState<SelectedItem>(null);
  const [pendingDeleteSkill, setPendingDeleteSkill] = useState<Skill | null>(null);
  const [editingDraft, setEditingDraft] = useState<Skill | null>(null);
  const [isNewDraft, setIsNewDraft] = useState(false);
  const [checklistText, setChecklistText] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [showImportExport, setShowImportExport] = useState(false);
  const [importText, setImportText] = useState("");
  const [hiddenTemplateIds, setHiddenTemplateIds] = useState<string[]>(() => readHiddenTemplateIds());

  useEffect(() => {
    if (!open) return;
    clearFeedback();
    void sys.ensureLoaded();
  }, [open, clearFeedback, sys.ensureLoaded]);

  const localizedTemplates = useMemo(() => {
    const list = getStarterSkillTemplates(locale);
    return list.length > 0 ? list : STARTER_SKILL_TEMPLATES;
  }, [locale]);

  const hiddenSet = useMemo(() => new Set(hiddenTemplateIds), [hiddenTemplateIds]);
  const visibleTemplates = useMemo(
    () => localizedTemplates.filter((tpl) => !hiddenSet.has(tpl.templateId)),
    [localizedTemplates, hiddenSet],
  );

  const allTags = useMemo(() => collectAllSkillTags(skills), [skills]);
  const filteredSkills = useMemo(
    () => filterSkills(skills, { category: categoryFilter, tag: tagFilter, query: searchQuery }),
    [skills, categoryFilter, tagFilter, searchQuery],
  );
  const filteredTemplates = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return visibleTemplates.filter((tpl) => {
      if (categoryFilter !== "all" && tpl.category !== categoryFilter) return false;
      if (!q) return true;
      return tpl.title.toLowerCase().includes(q)
        || tpl.subtitle.toLowerCase().includes(q)
        || tpl.tags.some((tag) => tag.toLowerCase().includes(q));
    });
  }, [visibleTemplates, categoryFilter, searchQuery]);

  const systemSkills = useMemo(() => sys.catalog?.skills ?? [], [sys.catalog]);
  const filteredSystemSkills = useMemo(
    () => filterAndSortSystemSkills(
      categoryFilter === "all" ? systemSkills : systemSkills.filter((skill) => skill.category === categoryFilter),
      searchQuery,
    ),
    [systemSkills, categoryFilter, searchQuery],
  );

  const showMine = sourceTab === "all" || sourceTab === "mine";
  const showTemplates = sourceTab === "all" || sourceTab === "templates";
  const showSystem = sourceTab === "system" || (sourceTab === "all" && searchQuery.trim().length > 0);
  const showSystemControls = sourceTab === "system" || (showSystem && filteredSystemSkills.length > 0);

  const selectedSkill = selected?.kind === "skill" ? skills.find((s) => s.id === selected.id) ?? null : null;
  const selectedTemplate = selected?.kind === "template"
    ? visibleTemplates.find((tpl) => tpl.templateId === selected.id) ?? null
    : null;
  const selectedSystemSkill = selected?.kind === "system"
    ? systemSkills.find((s) => s.id === selected.id) ?? null
    : null;
  const selectedTemplateInstalledSkill = selectedTemplate
    ? findInstalledSkillForTemplate(skills, selectedTemplate.templateId)
    : null;
  const selectedSystemUserOverride = selectedSystemSkill
    ? skills.find((s) => s.id === selectedSystemSkill.id || sanitizeSkillSlug(s.id) === sanitizeSkillSlug(selectedSystemSkill.id)) ?? null
    : null;

  useEffect(() => {
    if (open && selectedSystemSkill) {
      void sys.loadContent(selectedSystemSkill.id);
    }
  }, [open, selectedSystemSkill, sys.loadContent]);

  useEffect(() => {
    if (!open || editingDraft !== null) return;
    if (sourceTab === "system") {
      if (selected?.kind === "system" && systemSkills.some((s) => s.id === selected.id)) return;
      if (filteredSystemSkills.length > 0) {
        setSelected({ kind: "system", id: filteredSystemSkills[0].id });
        return;
      }
      if (systemSkills.length > 0) {
        setSelected({ kind: "system", id: systemSkills[0].id });
        return;
      }
      setSelected(null);
      return;
    }
    if (selected?.kind === "skill" && skills.some((s) => s.id === selected.id)) return;
    if (selected?.kind === "template" && visibleTemplates.some((tpl) => tpl.templateId === selected.id)) return;
    if (selected?.kind === "system" && showSystem && systemSkills.some((s) => s.id === selected.id)) return;
    if (activeSkillId && skills.some((s) => s.id === activeSkillId)) {
      setSelected({ kind: "skill", id: activeSkillId });
      return;
    }
    if (filteredSkills.length > 0) {
      setSelected({ kind: "skill", id: filteredSkills[0].id });
      return;
    }
    if (filteredTemplates.length > 0) {
      setSelected({ kind: "template", id: filteredTemplates[0].templateId });
      return;
    }
    if (skills.length > 0) {
      setSelected({ kind: "skill", id: skills[0].id });
      return;
    }
    if (visibleTemplates.length > 0) {
      setSelected({ kind: "template", id: visibleTemplates[0].templateId });
      return;
    }
    if (filteredSystemSkills.length > 0) {
      setSelected({ kind: "system", id: filteredSystemSkills[0].id });
      return;
    }
    setSelected(null);
  }, [
    open, editingDraft, sourceTab, showSystem, selected, activeSkillId,
    skills, visibleTemplates, filteredSkills, filteredTemplates,
    systemSkills, filteredSystemSkills,
  ]);

  const hideTemplate = (templateId: string) => {
    setHiddenTemplateIds((prev) => {
      if (prev.includes(templateId)) return prev;
      const next = [...prev, templateId];
      writeHiddenTemplateIds(next);
      return next;
    });
    if (selected?.kind === "template" && selected.id === templateId) {
      setSelected(null);
    }
  };

  const restoreAllTemplates = () => {
    setHiddenTemplateIds([]);
    writeHiddenTemplateIds([]);
  };

  const openEditor = (preset: Skill, creating: boolean) => {
    setEditingDraft({ ...preset, tags: [...preset.tags] });
    setIsNewDraft(creating);
    setChecklistText(preset.checklist.join("\n"));
    setFormError(null);
  };

  const handleSaveDraft = async () => {
    if (!editingDraft) return;
    const candidate: Skill = {
      ...editingDraft,
      title: editingDraft.title.trim(),
      subtitle: editingDraft.subtitle.trim(),
      systemPrompt: editingDraft.systemPrompt.trim(),
      version: editingDraft.version.trim() || "1.0.0",
      checklist: checklistText.split("\n").map((l) => l.trim()).filter(Boolean),
    };
    const errMsg = validateSkillDraft(candidate);
    if (errMsg) { setFormError(localizeSkillValidationError(locale, errMsg)); return; }
    if (await saveSkill(candidate)) {
      setEditingDraft(null);
      setFormError(null);
      if (sourceTab === "system") setSourceTab("all");
      setSelected({ kind: "skill", id: candidate.id });
    }
  };

  const handleForkSystemSkill = (skill: SystemSkillSummary, content: SystemSkillContent) => {
    const existing = skills.find(
      (item) => item.id === skill.id || sanitizeSkillSlug(item.id) === sanitizeSkillSlug(skill.id),
    );
    if (existing) {
      openEditor(existing, false);
      return;
    }
    openEditor(forkSystemSkillDraft(skill, content), true);
  };

  const handleRefreshAll = async () => {
    await Promise.all([refresh(), sys.refresh()]);
  };

  const handleInstallTemplate = async (tpl: SkillTemplate, alsoApply: boolean) => {
    const existing = findInstalledSkillForTemplate(skills, tpl.templateId);
    if (existing) {
      setSelected({ kind: "skill", id: existing.id });
      if (alsoApply && onApplySkill) {
        onApplySkill(existing);
      }
      return;
    }
    const next = templateToSkill(tpl);
    if (await saveSkill(next)) {
      setSelected({ kind: "skill", id: next.id });
      if (alsoApply && onApplySkill) {
        onApplySkill(next);
      }
    }
  };

  const handleConfirmDelete = async () => {
    if (!pendingDeleteSkill) return;
    const id = pendingDeleteSkill.id;
    setPendingDeleteSkill(null);
    if (await deleteSkill(id)) {
      if (selected?.kind === "skill" && selected.id === id) setSelected(null);
    }
  };

  const handleImport = async () => {
    if ((await importFromText(importText)) !== null) { setImportText(""); setShowImportExport(false); }
  };

  const noticeText = notice === "saved" ? t("skills.savedNotice")
    : notice === "deleted" ? t("skills.deletedNotice")
      : notice?.startsWith("imported:") ? t("skills.importSuccess", { count: Number(notice.split(":")[1] ?? 0) }) : null;

  const sourceTabs: ReadonlyArray<readonly [SourceTab, string]> = [
    ["all", t("skills.tabAll")],
    ["mine", t("skills.tabMine", { count: skills.length })],
    ["templates", t("skills.tabTemplates", { count: visibleTemplates.length })],
    ["system", t("skills.tabSystem", { count: systemSkills.length })],
  ];

  const installedLabel = tr(locale, "Installed", "已安装", "已安裝");
  const viewLabel = tr(locale, "View", "查看", "檢視");
  const hideTemplateLabel = tr(locale, "Hide template", "隐藏模板", "隱藏範本");
  const restoreTemplatesLabel = tr(
    locale,
    `Restore hidden (${hiddenTemplateIds.length})`,
    `恢复已隐藏 (${hiddenTemplateIds.length})`,
    `恢復已隱藏 (${hiddenTemplateIds.length})`,
  );

  return (
    <EntityView open={open} onClose={onClose} title={t("skills.title")} subtitle={t("skills.subtitle")}
      loading={loading || sys.loading} error={error ?? sys.error} formError={formError} notice={noticeText} onRefresh={handleRefreshAll}
      toolbar={
        <>
          <Button size="xs" variant="outline" onClick={() => setShowImportExport((v) => !v)}>
            <Upload className="h-3 w-3" />{t("skills.importExport")}
          </Button>
          <button type="button" className={CHARCOAL_XS} onClick={() => openEditor(createBlankSkillDraft(), true)}>
            <Plus className="h-3 w-3" />{t("skills.newSkill")}
          </button>
        </>
      }>
      {showImportExport && (
        <div className="rounded-2xl border border-[#e8e5df] dark:border-hairline bg-surface p-3.5 space-y-2.5 text-xs">
          <div className="flex flex-wrap items-center gap-1.5">
            <Button size="xs" variant="outline" disabled={skills.length === 0}
              onClick={() => triggerTextDownload(exportSkillsToJson(skills), "noexp-skills.json", "application/json;charset=utf-8")}>
              <Download className="h-3 w-3" />{t("skills.exportJson")}
            </Button>
            <Button size="xs" variant="outline" disabled={skills.length === 0}
              onClick={() => triggerTextDownload(exportSkillsToMarkdown(skills), "noexp-skills.md", "text/markdown;charset=utf-8")}>
              <FileText className="h-3 w-3" />{t("common.exportMarkdown")}
            </Button>
          </div>
          <div className="space-y-1.5">
            <label htmlFor="skills-import-textarea" className="font-medium text-ink-primary">{t("skills.importLabel")}</label>
            <textarea id="skills-import-textarea" rows={4} value={importText} onChange={(e) => setImportText(e.target.value)}
              placeholder={t("skills.importPlaceholder")}
              className="w-full rounded-lg border border-[#e5e2dc] dark:border-hairline bg-canvas p-2 font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none" />
            <div className="flex justify-end gap-1.5">
              <Button size="xs" variant="ghost" onClick={() => setShowImportExport(false)}>{t("common.cancel")}</Button>
              <button type="button" className={CHARCOAL_XS} disabled={saving || !importText.trim()} onClick={() => void handleImport()}>{t("skills.importAction")}</button>
            </div>
          </div>
        </div>
      )}

      {editingDraft ? (
        <div className="rounded-2xl border border-[#e8e5df] dark:border-hairline bg-surface p-5 space-y-3.5 text-xs">
          <div className="font-semibold text-sm text-ink-primary">{t(isNewDraft ? "skills.editorNewTitle" : "skills.editorEditTitle")}</div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="space-y-1"><span className="text-ink-secondary">{t("skills.fieldTitle")}</span><input type="text" value={editingDraft.title} onChange={(e) => setEditingDraft({ ...editingDraft, title: e.target.value })} className={INPUT} /></label>
            <label className="space-y-1"><span className="text-ink-secondary">{t("skills.fieldSubtitle")}</span><input type="text" value={editingDraft.subtitle} onChange={(e) => setEditingDraft({ ...editingDraft, subtitle: e.target.value })} className={INPUT} /></label>
            <label className="space-y-1">
              <span className="text-ink-secondary">{t("skills.fieldCategory")}</span>
              <Select wrapperClassName="flex w-full" value={editingDraft.category} onChange={(e) => { if (isSkillCategory(e.target.value)) setEditingDraft({ ...editingDraft, category: e.target.value }); }} className="border-[#e5e2dc] dark:border-hairline bg-canvas">
                {EDITABLE_SKILL_CATEGORIES.map((c) => <option key={c} value={c}>{t(`skills.category.${c}`)}</option>)}
              </Select>
            </label>
            <label className="space-y-1"><span className="text-ink-secondary">{t("skills.fieldVersion")}</span><input type="text" value={editingDraft.version} onChange={(e) => setEditingDraft({ ...editingDraft, version: e.target.value })} className={`${INPUT} font-mono`} /></label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-ink-secondary">{t("skills.fieldRole")}</span>
              <Select wrapperClassName="flex w-full" value={editingDraft.recommendedRole ?? ""} onChange={(e) => setEditingDraft({ ...editingDraft, recommendedRole: e.target.value || null })} className="border-[#e5e2dc] dark:border-hairline bg-canvas">
                <option value="">{t("schedules.fieldRoleNone")}</option>
                {SPECIALIST_ROLE_IDS.map((roleId) => <option key={roleId} value={roleId}>{t(`schedules.role.${roleId}`)}</option>)}
              </Select>
            </label>
          </div>
          <div className="space-y-1">
            <span className="text-ink-secondary">{t("common.tags")}</span>
            <TagListInput tags={editingDraft.tags} normalize={normalizeEntityTag} onChange={(tags) => setEditingDraft({ ...editingDraft, tags })} />
          </div>
          <label className="block space-y-1">
            <span className="text-ink-secondary">{t("skills.fieldChecklist")}</span>
            <textarea rows={3} value={checklistText} onChange={(e) => setChecklistText(e.target.value)}
              className="w-full rounded-lg border border-[#e5e2dc] dark:border-hairline bg-canvas p-2.5 text-xs text-ink-primary focus:border-strong focus:outline-none" />
          </label>
          <label className="block space-y-1">
            <span className="text-ink-secondary">{t("skills.fieldPrompt")}</span>
            <textarea rows={6} value={editingDraft.systemPrompt} onChange={(e) => setEditingDraft({ ...editingDraft, systemPrompt: e.target.value })}
              className="w-full rounded-lg border border-[#e5e2dc] dark:border-hairline bg-canvas p-2.5 font-mono text-[11.5px] text-ink-primary focus:border-strong focus:outline-none" />
          </label>
          <div className="flex justify-end gap-2 pt-1">
            <Button size="sm" variant="ghost" onClick={() => { setEditingDraft(null); setFormError(null); }}>{t("common.cancel")}</Button>
            <button type="button" className={CHARCOAL_SM} disabled={saving} onClick={() => void handleSaveDraft()}>{t("skills.saveButton")}</button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-3.5">
          {/* CREAO-style source tabs + monochrome category pills */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-hairline pb-2.5">
            <div role="tablist" aria-label={t("skills.title")} className="flex items-center gap-1">
              {sourceTabs.map(([id, label]) => (
                <button key={id} type="button" role="tab" data-testid={`skills-tab-${id}`} aria-selected={sourceTab === id} onClick={() => setSourceTab(id)}
                  className={cn(
                    "rounded-lg px-2.5 py-1 text-xs font-medium transition-colors",
                    sourceTab === id ? "bg-sidebar-active text-ink-primary" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                  )}>
                  {label}
                </button>
              ))}
            </div>
            <div className="flex flex-wrap items-center gap-1">
              {SKILL_CATEGORIES.map((cat) => (
                <button key={cat} type="button" onClick={() => setCategoryFilter(cat)}
                  className={cn(
                    "rounded-full border px-2.5 py-0.5 text-[11px] transition-colors",
                    categoryFilter === cat
                      ? "border-[#1f1f1f] bg-[#1f1f1f] text-white font-medium dark:border-primary dark:bg-primary dark:text-primary-ink"
                      : "border-[#e8e5df] dark:border-hairline bg-surface text-ink-secondary hover:text-ink-primary",
                  )}>
                  {t(`skills.category.${cat}`)}
                </button>
              ))}
            </div>
          </div>

          {showSystemControls && (
            <SystemSkillsControlBar
              catalog={sys.catalog}
              loading={sys.loading}
              saving={sys.saving}
              onApplyPrefOp={(op) => void sys.applyPrefOp(op)}
            />
          )}

          {/* CREAO 2-column full-height Master-Detail Layout */}
          <div className="grid grid-cols-1 md:grid-cols-[272px_minmax(0,1fr)] gap-4 md:h-[calc(100dvh-236px)] md:min-h-[460px]">
            <div className="rounded-2xl border border-[#e8e5df] dark:border-hairline bg-surface p-3 flex flex-col gap-2.5 min-h-0 overflow-hidden">
              <div className="relative shrink-0">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
                <input type="search" value={searchQuery} onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder={t("skills.searchPlaceholder")}
                  className="h-8 w-full rounded-lg border border-[#e5e2dc] dark:border-hairline bg-canvas pl-8 pr-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none" />
              </div>
              {allTags.length > 0 && (
                <div className="flex flex-wrap gap-1 shrink-0">
                  {allTags.map((tag) => (
                    <button key={tag} type="button" onClick={() => setTagFilter(tagFilter === tag ? null : tag)}
                      className={cn(
                        "rounded-md border px-1.5 py-0.5 font-mono text-[10px] transition-colors",
                        tagFilter === tag
                          ? "border-[#1f1f1f] bg-[#1f1f1f] text-white dark:border-primary dark:bg-primary dark:text-primary-ink"
                          : "border-hairline bg-canvas text-ink-muted hover:text-ink-primary",
                      )}>
                      #{tag}
                    </button>
                  ))}
                </div>
              )}

              <div className="min-h-0 flex-1 overflow-y-auto space-y-3 pr-0.5">
                {showMine && (
                  <div className="space-y-1">
                    <div className="px-1.5 text-[11px] font-medium text-ink-muted">{t("skills.groupMine", { count: filteredSkills.length })}</div>
                    {filteredSkills.length === 0 ? (
                      <p className="px-2 py-2 text-[11.5px] text-ink-muted">{t("skills.emptyMine")}</p>
                    ) : (
                      filteredSkills.map((skill) => {
                        const isSel = selected?.kind === "skill" && selected.id === skill.id;
                        const isApplied = activeSkillId === skill.id;
                        return (
                          <div key={skill.id} data-skill-id={skill.id}
                            className={cn(
                              "group flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs transition-colors",
                              isSel ? "bg-sidebar-active text-ink-primary font-medium" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                            )}>
                            <button type="button" onClick={() => setSelected({ kind: "skill", id: skill.id })}
                              className="flex min-w-0 flex-1 items-center gap-2 text-left">
                              <Sparkles className={cn("h-3.5 w-3.5 shrink-0", isApplied ? "text-ink-primary" : "text-ink-muted")} />
                              <span className="truncate">{skill.title}</span>
                            </button>
                            <button type="button" disabled={saving} aria-label={t("common.delete")} title={t("common.delete")}
                              onClick={(e) => { e.stopPropagation(); setPendingDeleteSkill(skill); }}
                              className="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 hover:bg-[var(--accent-rose-soft)] text-ink-muted hover:text-accent-rose transition-opacity">
                              <Trash2 className="h-3 w-3" />
                            </button>
                          </div>
                        );
                      })
                    )}
                  </div>
                )}

                {showTemplates && (
                  <div className="space-y-1">
                    <div className="flex items-center justify-between gap-1 px-1.5">
                      <span className="text-[11px] font-medium text-ink-muted">{t("skills.groupTemplates", { count: filteredTemplates.length })}</span>
                      {hiddenTemplateIds.length > 0 && (
                        <button
                          type="button"
                          data-testid="skills-restore-templates"
                          onClick={restoreAllTemplates}
                          className="inline-flex items-center gap-1 text-[10.5px] text-ink-muted hover:text-ink-primary"
                        >
                          <RotateCcw className="h-2.5 w-2.5" />
                          <span>{restoreTemplatesLabel}</span>
                        </button>
                      )}
                    </div>
                    {filteredTemplates.map((tpl) => {
                      const isSel = selected?.kind === "template" && selected.id === tpl.templateId;
                      const isInstalled = findInstalledSkillForTemplate(skills, tpl.templateId) !== null;
                      return (
                        <div key={tpl.templateId} data-template-id={tpl.templateId}
                          className={cn(
                            "group flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs transition-colors",
                            isSel ? "bg-sidebar-active text-ink-primary font-medium" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                          )}>
                          <button type="button" onClick={() => setSelected({ kind: "template", id: tpl.templateId })}
                            className="flex min-w-0 flex-1 items-center gap-2 text-left">
                            <BookOpen className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
                            <span className="truncate flex-1">{tpl.title}</span>
                            {isInstalled && (
                              <span className="shrink-0 rounded bg-subtle px-1.5 py-0.5 text-[10px] font-normal text-ink-muted">{installedLabel}</span>
                            )}
                          </button>
                          <button
                            type="button"
                            aria-label={hideTemplateLabel}
                            title={hideTemplateLabel}
                            onClick={(e) => { e.stopPropagation(); hideTemplate(tpl.templateId); }}
                            className="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 hover:bg-subtle text-ink-muted hover:text-ink-primary transition-opacity"
                          >
                            <EyeOff className="h-3 w-3" />
                          </button>
                        </div>
                      );
                    })}
                  </div>
                )}

                {showSystem && (
                  <div className="space-y-1">
                    <div className="px-1.5 text-[11px] font-medium text-ink-muted">
                      {t("skills.groupSystem", { count: filteredSystemSkills.length })}
                    </div>
                    {filteredSystemSkills.length === 0 ? (
                      <p className="px-2 py-2 text-[11.5px] text-ink-muted">{t("skills.emptySystem")}</p>
                    ) : (
                      filteredSystemSkills.map((skill) => {
                        const isSel = selected?.kind === "system" && selected.id === skill.id;
                        return (
                          <div
                            key={skill.id}
                            data-testid={`system-skill-row-${skill.id}`}
                            data-system-skill-id={skill.id}
                            data-enabled={skill.enabled ? "true" : "false"}
                            className={cn(
                              "rounded-lg px-2 py-1.5 text-xs transition-colors",
                              isSel ? "bg-sidebar-active text-ink-primary font-medium" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                              !skill.enabled && "opacity-55",
                            )}
                          >
                            <button
                              type="button"
                              onClick={() => setSelected({ kind: "system", id: skill.id })}
                              className="flex w-full min-w-0 flex-col gap-0.5 text-left"
                            >
                              <div className="flex items-center justify-between gap-1.5 min-w-0">
                                <span className="flex items-center gap-1.5 min-w-0">
                                  <span
                                    aria-hidden="true"
                                    className={cn(
                                      "h-1.5 w-1.5 rounded-full shrink-0",
                                      skill.enabled ? "bg-accent-emerald" : "bg-ink-muted/50",
                                    )}
                                  />
                                  <span className="truncate">{skill.name}</span>
                                </span>
                                <span className="shrink-0 rounded bg-subtle px-1 py-0.5 text-[9.5px] font-normal text-ink-muted">
                                  {t(`skills.systemKindShort.${skill.kind}`)}
                                </span>
                              </div>
                              <div className="pl-3 font-mono text-[10px] text-ink-muted truncate">{skill.slashCommand}</div>
                            </button>
                          </div>
                        );
                      })
                    )}
                  </div>
                )}
              </div>
            </div>

            <div className="rounded-2xl border border-[#e8e5df] dark:border-hairline bg-surface p-5 flex flex-col min-h-0 overflow-y-auto">
              {selectedSkill ? (
                <div className="space-y-4 text-xs">
                  <div className="flex flex-wrap items-start justify-between gap-3 border-b border-hairline pb-3.5">
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Sparkles className="h-4 w-4 text-neutral-700 dark:text-ink-secondary shrink-0" />
                        <h3 className="text-base font-semibold text-ink-primary">{selectedSkill.title}</h3>
                        <Badge variant="neutral">{t(`skills.category.${selectedSkill.category}`)}</Badge>
                        <Badge variant="neutral">v{selectedSkill.version}</Badge>
                        {selectedSkill.recommendedRole && <Badge variant="emerald">{t("skills.recommendedRole", { role: selectedSkill.recommendedRole })}</Badge>}
                      </div>
                      {selectedSkill.subtitle && <p className="text-ink-secondary leading-relaxed">{selectedSkill.subtitle}</p>}
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {onApplySkill && (
                        <button type="button" className={CHARCOAL_XS} onClick={() => onApplySkill(selectedSkill)}>
                          <Play className="h-3 w-3" />{t("skills.applyButton")}
                        </button>
                      )}
                      <Button size="xs" variant="outline" onClick={() => openEditor(selectedSkill, false)}><Pencil className="h-3 w-3" />{t("common.edit")}</Button>
                      <Button size="xs" variant="ghost" onClick={() => openEditor(duplicateSkillAsCustom(selectedSkill), true)}><Copy className="h-3 w-3" />{t("skills.duplicateButton")}</Button>
                      <Button size="xs" variant="ghost" disabled={saving} onClick={() => setPendingDeleteSkill(selectedSkill)}>
                        <Trash2 className="h-3 w-3 text-accent-rose" />{t("common.delete")}
                      </Button>
                    </div>
                  </div>
                  {selectedSkill.tags.length > 0 && <div className="flex flex-wrap gap-1">{selectedSkill.tags.map((tag) => <Badge key={tag} variant="neutral">#{tag}</Badge>)}</div>}
                  {selectedSkill.checklist.length > 0 && (
                    <div className="rounded-xl border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas/70 p-3.5 space-y-1.5">
                      <div className="flex items-center gap-1.5 text-[11px] font-medium text-ink-muted">
                        <ListChecks className="h-3.5 w-3.5" /><span>{t("skills.checklistTitle", { count: selectedSkill.checklist.length })}</span>
                      </div>
                      <ul className="list-disc pl-4 text-xs text-ink-secondary space-y-1">
                        {selectedSkill.checklist.map((item, i) => <li key={i}>{item}</li>)}
                      </ul>
                    </div>
                  )}
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium uppercase tracking-wider text-ink-muted">SKILL.md</div>
                    <pre className="whitespace-pre-wrap rounded-xl border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas p-3.5 font-mono text-[11.5px] leading-relaxed text-ink-primary">{selectedSkill.systemPrompt}</pre>
                  </div>
                </div>
              ) : selectedTemplate ? (
                <div className="space-y-4 text-xs">
                  <div className="flex flex-wrap items-start justify-between gap-3 border-b border-hairline pb-3.5">
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <BookOpen className="h-4 w-4 text-neutral-600 dark:text-ink-muted shrink-0" />
                        <h3 className="text-base font-semibold text-ink-primary">{selectedTemplate.title}</h3>
                        <Badge variant="neutral">{t(`skills.category.${selectedTemplate.category}`)}</Badge>
                        <Badge variant="neutral">v{selectedTemplate.version}</Badge>
                        {selectedTemplateInstalledSkill && (
                          <Badge variant="emerald" data-testid="skills-template-installed-badge">
                            <Check className="h-2.5 w-2.5" />{installedLabel}
                          </Badge>
                        )}
                      </div>
                      <p className="text-ink-secondary leading-relaxed">{selectedTemplate.subtitle}</p>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <button type="button" className={CHARCOAL_XS} disabled={saving} onClick={() => void handleInstallTemplate(selectedTemplate, true)}>
                        <Play className="h-3 w-3" />{t("skills.tryInChat")}
                      </button>
                      {selectedTemplateInstalledSkill ? (
                        <Button
                          size="xs"
                          variant="outline"
                          data-testid="skills-template-view-installed"
                          onClick={() => setSelected({ kind: "skill", id: selectedTemplateInstalledSkill.id })}
                        >
                          <Eye className="h-3 w-3" />{viewLabel}
                        </Button>
                      ) : (
                        <Button size="xs" variant="outline" disabled={saving} onClick={() => void handleInstallTemplate(selectedTemplate, false)}>
                          <Plus className="h-3 w-3" />{t("skills.installTemplate")}
                        </Button>
                      )}
                      <Button size="xs" variant="outline" onClick={() => hideTemplate(selectedTemplate.templateId)} title={hideTemplateLabel}>
                        <EyeOff className="h-3 w-3" /><span>{hideTemplateLabel}</span>
                      </Button>
                    </div>
                  </div>
                  <div className="flex flex-wrap gap-1">{selectedTemplate.tags.map((tag) => <Badge key={tag} variant="neutral">#{tag}</Badge>)}</div>
                  <div className="rounded-xl border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas/70 p-3.5 space-y-1.5">
                    <div className="flex items-center gap-1.5 text-[11px] font-medium text-ink-muted">
                      <ListChecks className="h-3.5 w-3.5" /><span>{t("skills.checklistTitle", { count: selectedTemplate.checklist.length })}</span>
                    </div>
                    <ul className="list-disc pl-4 text-xs text-ink-secondary space-y-1">
                      {selectedTemplate.checklist.map((item, i) => <li key={i}>{item}</li>)}
                    </ul>
                  </div>
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium uppercase tracking-wider text-ink-muted">SKILL.md</div>
                    <pre className="whitespace-pre-wrap rounded-xl border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas p-3.5 font-mono text-[11.5px] leading-relaxed text-ink-primary">{selectedTemplate.systemPrompt}</pre>
                  </div>
                </div>
              ) : selectedSystemSkill ? (
                <SystemSkillDetail
                  skill={selectedSystemSkill}
                  packEnabled={sys.catalog?.preferences.packEnabled ?? false}
                  autoRouteMandate={sys.catalog?.preferences.autoRouteMandate ?? false}
                  saving={sys.saving}
                  existingUserSkill={selectedSystemUserOverride}
                  content={sys.contentById[selectedSystemSkill.id] ?? null}
                  contentLoading={sys.contentLoadingId === selectedSystemSkill.id}
                  contentError={sys.contentErrorId === selectedSystemSkill.id ? sys.contentError : null}
                  onRetryContent={() => void sys.loadContent(selectedSystemSkill.id)}
                  onToggleEnabled={(id, enabled) => void sys.applyPrefOp({ op: "set_skill_enabled", id, enabled })}
                  onUseInChat={onUseSystemSkill}
                  onEditUserOverride={(override) => openEditor(override, false)}
                  onForkToCustom={handleForkSystemSkill}
                />
              ) : (
                <div className="m-auto flex max-w-xs flex-col items-center gap-2 text-center py-12">
                  <div className="grid h-10 w-10 place-items-center rounded-xl border border-hairline bg-canvas text-ink-muted">
                    <BookOpen className="h-5 w-5" strokeWidth={1.5} />
                  </div>
                  <h3 className="text-sm font-medium text-ink-primary">{t("skills.selectPromptTitle")}</h3>
                  <p className="text-xs text-ink-secondary">{t("skills.selectPromptDesc")}</p>
                  {hiddenTemplateIds.length > 0 && (
                    <Button size="xs" variant="outline" onClick={restoreAllTemplates} className="mt-1">
                      <RotateCcw className="h-3 w-3" />{restoreTemplatesLabel}
                    </Button>
                  )}
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      <ConfirmDeleteModal open={pendingDeleteSkill !== null} title={t("common.delete")} description={pendingDeleteSkill?.title}
        busy={saving} onCancel={() => setPendingDeleteSkill(null)} onConfirm={() => void handleConfirmDelete()} />
    </EntityView>
  );
}
