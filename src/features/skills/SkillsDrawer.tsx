/**
 * 职责：CREAO 1:1 双栏主从式技能库管理页面（左侧分组检索与快捷删除，右侧详情预览、在对话中试用、模板一键安装、编辑与确认删除）。
 * 边界与依赖：复用 `@/ui/EntityDrawer`、`@/ui/EntityView`，数据源自 `@/core/skillsCatalog`、`./store` 与 `./skillTemplates`，零跨 `features/` 依赖。
 * 核心不变量/约束：零 `as` 类型断言；内置模板不写入初始 SQLite，安装后才持久化且支持自由编辑与确认删除。
 */
import { useEffect, useMemo, useState } from "react";
import { BookOpen, Copy, Download, FileText, ListChecks, Pencil, Play, Plus, Search, Sparkles, Trash2, Upload } from "lucide-react";
import type { Skill } from "@/core/bindings";
import { SPECIALIST_ROLE_IDS } from "@/core/delegateRoles";
import { useI18n } from "@/core/i18n";
import { normalizeEntityTag } from "@/core/skillHelpers";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { triggerTextDownload } from "@/ui/download";
import { ConfirmDeleteModal, TagListInput } from "@/ui/EntityDrawer";
import { EntityView } from "@/ui/EntityView";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  collectAllSkillTags, createBlankSkillDraft, duplicateSkillAsCustom,
  EDITABLE_SKILL_CATEGORIES, exportSkillsToJson, exportSkillsToMarkdown,
  filterSkills, isSkillCategory, SKILL_CATEGORIES, validateSkillDraft,
} from "@/features/skills/skillLogic";
import { STARTER_SKILL_TEMPLATES, templateToSkill, type SkillTemplate } from "@/features/skills/skillTemplates";
import { useSkillsStore } from "@/features/skills/store";

export interface SkillsDrawerProps {
  open: boolean;
  onClose: () => void;
  activeSkillId?: string | null;
  onApplySkill?: (skill: Skill) => void;
}

type SourceTab = "all" | "mine" | "templates";
type SelectedItem = { kind: "skill"; id: string } | { kind: "template"; id: string } | null;

const INPUT = "h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary focus:border-accent-warm focus:outline-none";

export function SkillsDrawer({ open, onClose, activeSkillId = null, onApplySkill }: SkillsDrawerProps) {
  const { t } = useI18n();
  const skills = useSkillsCatalog((s) => s.skills);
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

  useEffect(() => { if (open) clearFeedback(); }, [open, clearFeedback]);

  const allTags = useMemo(() => collectAllSkillTags(skills), [skills]);
  const filteredSkills = useMemo(
    () => filterSkills(skills, { category: categoryFilter, tag: tagFilter, query: searchQuery }),
    [skills, categoryFilter, tagFilter, searchQuery],
  );
  const filteredTemplates = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return STARTER_SKILL_TEMPLATES.filter((tpl) => {
      if (categoryFilter !== "all" && tpl.category !== categoryFilter) return false;
      if (!q) return true;
      return tpl.title.toLowerCase().includes(q)
        || tpl.subtitle.toLowerCase().includes(q)
        || tpl.tags.some((tag) => tag.toLowerCase().includes(q));
    });
  }, [categoryFilter, searchQuery]);

  const selectedSkill = selected?.kind === "skill" ? skills.find((s) => s.id === selected.id) ?? null : null;
  const selectedTemplate = selected?.kind === "template"
    ? STARTER_SKILL_TEMPLATES.find((tpl) => tpl.templateId === selected.id) ?? null
    : null;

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
    if (errMsg) { setFormError(errMsg); return; }
    if (await saveSkill(candidate)) {
      setEditingDraft(null);
      setFormError(null);
      setSelected({ kind: "skill", id: candidate.id });
    }
  };

  const handleInstallTemplate = async (tpl: SkillTemplate, alsoApply: boolean) => {
    const next = templateToSkill(tpl);
    if (await saveSkill(next)) {
      setSelected({ kind: "skill", id: next.id });
      if (alsoApply && onApplySkill) {
        onApplySkill(next);
        onClose();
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

  const showMine = sourceTab === "all" || sourceTab === "mine";
  const showTemplates = sourceTab === "all" || sourceTab === "templates";

  return (
    <EntityView open={open} onClose={onClose} title={t("skills.title")} subtitle={t("skills.subtitle")}
      loading={loading} error={error} formError={formError} notice={noticeText} onRefresh={refresh}
      toolbar={
        <>
          <Button size="xs" variant="outline" onClick={() => setShowImportExport((v) => !v)}>
            <Upload className="h-3 w-3" />{t("skills.importExport")}
          </Button>
          <Button size="xs" variant="accent" onClick={() => openEditor(createBlankSkillDraft(), true)}>
            <Plus className="h-3 w-3" />{t("skills.newSkill")}
          </Button>
        </>
      }>
      {showImportExport && (
        <div className="rounded-xl border border-hairline bg-surface p-3 space-y-2.5 text-xs">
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
              className="w-full rounded-lg border border-hairline bg-canvas p-2 font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none" />
            <div className="flex justify-end gap-1.5">
              <Button size="xs" variant="ghost" onClick={() => setShowImportExport(false)}>{t("common.cancel")}</Button>
              <Button size="xs" variant="accent" disabled={saving || !importText.trim()} onClick={() => void handleImport()}>{t("skills.importAction")}</Button>
            </div>
          </div>
        </div>
      )}

      {editingDraft ? (
        <div className="rounded-xl border border-accent-warm/35 bg-surface p-4 space-y-3 text-xs">
          <div className="font-semibold text-sm text-ink-primary">{t(isNewDraft ? "skills.editorNewTitle" : "skills.editorEditTitle")}</div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <label className="space-y-1"><span className="text-ink-secondary">{t("skills.fieldTitle")}</span><input type="text" value={editingDraft.title} onChange={(e) => setEditingDraft({ ...editingDraft, title: e.target.value })} className={INPUT} /></label>
            <label className="space-y-1"><span className="text-ink-secondary">{t("skills.fieldSubtitle")}</span><input type="text" value={editingDraft.subtitle} onChange={(e) => setEditingDraft({ ...editingDraft, subtitle: e.target.value })} className={INPUT} /></label>
            <label className="space-y-1">
              <span className="text-ink-secondary">{t("skills.fieldCategory")}</span>
              <select value={editingDraft.category} onChange={(e) => { if (isSkillCategory(e.target.value)) setEditingDraft({ ...editingDraft, category: e.target.value }); }} className={INPUT}>
                {EDITABLE_SKILL_CATEGORIES.map((c) => <option key={c} value={c}>{t(`skills.category.${c}`)}</option>)}
              </select>
            </label>
            <label className="space-y-1"><span className="text-ink-secondary">{t("skills.fieldVersion")}</span><input type="text" value={editingDraft.version} onChange={(e) => setEditingDraft({ ...editingDraft, version: e.target.value })} className={`${INPUT} font-mono`} /></label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-ink-secondary">{t("skills.fieldRole")}</span>
              <select value={editingDraft.recommendedRole ?? ""} onChange={(e) => setEditingDraft({ ...editingDraft, recommendedRole: e.target.value || null })} className={INPUT}>
                <option value="">{t("schedules.fieldRoleNone")}</option>
                {SPECIALIST_ROLE_IDS.map((roleId) => <option key={roleId} value={roleId}>{t(`schedules.role.${roleId}`)}</option>)}
              </select>
            </label>
          </div>
          <div className="space-y-1">
            <span className="text-ink-secondary">{t("common.tags")}</span>
            <TagListInput tags={editingDraft.tags} normalize={normalizeEntityTag} onChange={(tags) => setEditingDraft({ ...editingDraft, tags })} />
          </div>
          <label className="block space-y-1">
            <span className="text-ink-secondary">{t("skills.fieldChecklist")}</span>
            <textarea rows={3} value={checklistText} onChange={(e) => setChecklistText(e.target.value)}
              className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none" />
          </label>
          <label className="block space-y-1">
            <span className="text-ink-secondary">{t("skills.fieldPrompt")}</span>
            <textarea rows={6} value={editingDraft.systemPrompt} onChange={(e) => setEditingDraft({ ...editingDraft, systemPrompt: e.target.value })}
              className="w-full rounded-lg border border-hairline bg-elevated p-2 font-mono text-[11.5px] text-ink-primary focus:border-accent-warm focus:outline-none" />
          </label>
          <div className="flex justify-end gap-1.5 pt-1">
            <Button size="sm" variant="ghost" onClick={() => { setEditingDraft(null); setFormError(null); }}>{t("common.cancel")}</Button>
            <Button size="sm" variant="accent" disabled={saving} onClick={() => void handleSaveDraft()}>{t("skills.saveButton")}</Button>
          </div>
        </div>
      ) : (
        <div className="space-y-3">
          {/* CREAO-style source tabs + category pills */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-hairline pb-2">
            <div role="tablist" aria-label={t("skills.title")} className="flex items-center gap-1">
              {([
                ["all", t("skills.tabAll")],
                ["mine", t("skills.tabMine", { count: skills.length })],
                ["templates", t("skills.tabTemplates", { count: STARTER_SKILL_TEMPLATES.length })],
              ] as const).map(([id, label]) => (
                <button key={id} type="button" role="tab" aria-selected={sourceTab === id} onClick={() => setSourceTab(id)}
                  className={cn(
                    "rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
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
                    "rounded-full border px-2 py-0.5 text-[11px] transition-colors",
                    categoryFilter === cat ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm font-medium" : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary",
                  )}>
                  {t(`skills.category.${cat}`)}
                </button>
              ))}
            </div>
          </div>

          {/* CREAO 2-column Master-Detail Layout */}
          <div className="grid grid-cols-1 md:grid-cols-[260px_minmax(0,1fr)] gap-4 min-h-[420px]">
            <div className="rounded-xl border border-hairline bg-surface p-2.5 flex flex-col gap-2.5">
              <div className="relative">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
                <input type="search" value={searchQuery} onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder={t("skills.searchPlaceholder")}
                  className="h-8 w-full rounded-lg border border-hairline bg-canvas pl-8 pr-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none" />
              </div>
              {allTags.length > 0 && (
                <div className="flex flex-wrap gap-1">
                  {allTags.map((tag) => (
                    <button key={tag} type="button" onClick={() => setTagFilter(tagFilter === tag ? null : tag)}
                      className={cn(
                        "rounded-md border px-1.5 py-0.5 font-mono text-[10px] transition-colors",
                        tagFilter === tag ? "border-accent-cool/50 bg-[var(--accent-cool-soft)] text-accent-cool" : "border-hairline bg-canvas text-ink-muted hover:text-ink-primary",
                      )}>
                      #{tag}
                    </button>
                  ))}
                </div>
              )}

              <div className="flex-1 overflow-y-auto space-y-3 pr-0.5">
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
                              <Sparkles className={cn("h-3.5 w-3.5 shrink-0", isApplied ? "text-accent-warm" : "text-ink-muted")} />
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
                    <div className="px-1.5 text-[11px] font-medium text-ink-muted">{t("skills.groupTemplates", { count: filteredTemplates.length })}</div>
                    {filteredTemplates.map((tpl) => {
                      const isSel = selected?.kind === "template" && selected.id === tpl.templateId;
                      return (
                        <button key={tpl.templateId} type="button" onClick={() => setSelected({ kind: "template", id: tpl.templateId })}
                          className={cn(
                            "flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors",
                            isSel ? "bg-sidebar-active text-ink-primary font-medium" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                          )}>
                          <BookOpen className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
                          <span className="truncate">{tpl.title}</span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>

            <div className="rounded-xl border border-hairline bg-surface p-5 flex flex-col">
              {selectedSkill ? (
                <div className="space-y-4 text-xs">
                  <div className="flex flex-wrap items-start justify-between gap-3 border-b border-hairline pb-3">
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Sparkles className="h-4 w-4 text-accent-warm shrink-0" />
                        <h3 className="text-base font-semibold text-ink-primary">{selectedSkill.title}</h3>
                        <Badge variant="cool">{t(`skills.category.${selectedSkill.category}`)}</Badge>
                        <Badge variant="neutral">v{selectedSkill.version}</Badge>
                        {selectedSkill.recommendedRole && <Badge variant="emerald">{t("skills.recommendedRole", { role: selectedSkill.recommendedRole })}</Badge>}
                      </div>
                      {selectedSkill.subtitle && <p className="text-ink-secondary">{selectedSkill.subtitle}</p>}
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {onApplySkill && (
                        <Button size="xs" variant="accent" onClick={() => { onApplySkill(selectedSkill); onClose(); }}>
                          <Play className="h-3 w-3" />{t("skills.tryInChat")}
                        </Button>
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
                    <div className="rounded-lg border border-hairline bg-canvas/70 p-3 space-y-1">
                      <div className="flex items-center gap-1 text-[11px] font-medium text-ink-muted">
                        <ListChecks className="h-3.5 w-3.5" /><span>{t("skills.checklistTitle", { count: selectedSkill.checklist.length })}</span>
                      </div>
                      <ul className="list-disc pl-4 text-xs text-ink-secondary space-y-1">
                        {selectedSkill.checklist.map((item, i) => <li key={i}>{item}</li>)}
                      </ul>
                    </div>
                  )}
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium uppercase tracking-wider text-ink-muted">SKILL.md</div>
                    <pre className="whitespace-pre-wrap rounded-lg border border-hairline bg-canvas p-3 font-mono text-[11.5px] leading-relaxed text-ink-primary">{selectedSkill.systemPrompt}</pre>
                  </div>
                </div>
              ) : selectedTemplate ? (
                <div className="space-y-4 text-xs">
                  <div className="flex flex-wrap items-start justify-between gap-3 border-b border-hairline pb-3">
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <BookOpen className="h-4 w-4 text-accent-cool shrink-0" />
                        <h3 className="text-base font-semibold text-ink-primary">{selectedTemplate.title}</h3>
                        <Badge variant="cool">{t(`skills.category.${selectedTemplate.category}`)}</Badge>
                        <Badge variant="neutral">v{selectedTemplate.version}</Badge>
                      </div>
                      <p className="text-ink-secondary">{selectedTemplate.subtitle}</p>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Button size="xs" variant="accent" disabled={saving} onClick={() => void handleInstallTemplate(selectedTemplate, true)}>
                        <Play className="h-3 w-3" />{t("skills.tryInChat")}
                      </Button>
                      <Button size="xs" variant="outline" disabled={saving} onClick={() => void handleInstallTemplate(selectedTemplate, false)}>
                        <Plus className="h-3 w-3" />{t("skills.installTemplate")}
                      </Button>
                    </div>
                  </div>
                  <div className="flex flex-wrap gap-1">{selectedTemplate.tags.map((tag) => <Badge key={tag} variant="neutral">#{tag}</Badge>)}</div>
                  <div className="rounded-lg border border-hairline bg-canvas/70 p-3 space-y-1">
                    <div className="flex items-center gap-1 text-[11px] font-medium text-ink-muted">
                      <ListChecks className="h-3.5 w-3.5" /><span>{t("skills.checklistTitle", { count: selectedTemplate.checklist.length })}</span>
                    </div>
                    <ul className="list-disc pl-4 text-xs text-ink-secondary space-y-1">
                      {selectedTemplate.checklist.map((item, i) => <li key={i}>{item}</li>)}
                    </ul>
                  </div>
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium uppercase tracking-wider text-ink-muted">SKILL.md</div>
                    <pre className="whitespace-pre-wrap rounded-lg border border-hairline bg-canvas p-3 font-mono text-[11.5px] leading-relaxed text-ink-primary">{selectedTemplate.systemPrompt}</pre>
                  </div>
                </div>
              ) : (
                <div className="m-auto flex max-w-xs flex-col items-center gap-2 text-center py-12">
                  <div className="grid h-10 w-10 place-items-center rounded-xl border border-hairline bg-canvas text-ink-muted">
                    <BookOpen className="h-5 w-5" strokeWidth={1.5} />
                  </div>
                  <h3 className="text-sm font-medium text-ink-primary">{t("skills.selectPromptTitle")}</h3>
                  <p className="text-xs text-ink-secondary">{t("skills.selectPromptDesc")}</p>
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
