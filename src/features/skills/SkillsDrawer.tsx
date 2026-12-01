import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Download,
  FileText,
  ListChecks,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import type { ScenarioPreset, SkillCategory } from "@/core/bindings";
import { SPECIALIST_ROLE_IDS } from "@/core/delegateRoles";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { normalizeEntityTag } from "@/core/skillHelpers";
import { triggerTextDownload } from "@/ui/download";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer } from "@/ui/primitives";
import {
  collectAllSkillTags,
  createBlankSkillDraft,
  duplicateSkillAsCustom,
  EDITABLE_SKILL_CATEGORIES,
  exportSkillsToJson,
  exportSkillsToMarkdown,
  filterSkills,
  SKILL_CATEGORIES,
  validateSkillDraft,
} from "@/features/skills/skillLogic";
import { useSkillsStore } from "@/features/skills/store";

export interface SkillsDrawerProps {
  open: boolean;
  onClose: () => void;
  activeSkillId?: string | null;
  onApplySkill?: (skill: ScenarioPreset) => void;
  onSkillsChanged?: () => void;
}

export function SkillsDrawer({
  open,
  onClose,
  activeSkillId = null,
  onApplySkill,
  onSkillsChanged,
}: SkillsDrawerProps) {
  const { t: tp } = useI18n();
  const {
    skills,
    loading,
    saving,
    error,
    notice,
    categoryFilter,
    tagFilter,
    searchQuery,
    clearFeedback,
    setCategoryFilter,
    setTagFilter,
    setSearchQuery,
    refresh,
    saveSkill,
    deleteSkill,
    importFromText,
  } = useSkillsStore();

  const [editingDraft, setEditingDraft] = useState<ScenarioPreset | null>(null);
  const [isNewDraft, setIsNewDraft] = useState(false);
  const [tagInput, setTagInput] = useState("");
  const [checklistText, setChecklistText] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [showImportExport, setShowImportExport] = useState(false);
  const [importText, setImportText] = useState("");

  const allTags = useMemo(() => collectAllSkillTags(skills), [skills]);
  const filteredSkills = useMemo(
    () =>
      filterSkills(skills, {
        category: categoryFilter,
        tag: tagFilter,
        query: searchQuery,
      }),
    [skills, categoryFilter, tagFilter, searchQuery],
  );

  const openEditor = (preset: ScenarioPreset, creating: boolean) => {
    setEditingDraft({ ...preset, tags: [...preset.tags] });
    setIsNewDraft(creating);
    setChecklistText(preset.checklist.join("\n"));
    setTagInput("");
    setFormError(null);
  };

  const handleAddTag = () => {
    if (!editingDraft) return;
    const norm = normalizeEntityTag(tagInput);
    if (!norm) return;
    if (!editingDraft.tags.includes(norm)) {
      setEditingDraft({ ...editingDraft, tags: [...editingDraft.tags, norm] });
    }
    setTagInput("");
  };

  const handleSaveDraft = async () => {
    if (!editingDraft) return;
    const candidate: ScenarioPreset = {
      ...editingDraft,
      title: editingDraft.title.trim(),
      subtitle: editingDraft.subtitle.trim(),
      systemPrompt: editingDraft.systemPrompt.trim(),
      version: editingDraft.version.trim() || "1.0.0",
      checklist: checklistText
        .split("\n")
        .map((l) => l.trim())
        .filter(Boolean),
    };
    const errMsg = validateSkillDraft(candidate);
    if (errMsg) {
      setFormError(errMsg);
      return;
    }
    const saved = await saveSkill(candidate);
    if (saved) {
      setEditingDraft(null);
      setFormError(null);
      onSkillsChanged?.();
    }
  };

  const handleImport = async () => {
    const count = await importFromText(importText);
    if (count !== null) {
      setImportText("");
      setShowImportExport(false);
      onSkillsChanged?.();
    }
  };

  const handleDeleteSkill = async (skillId: string) => {
    const ok = await deleteSkill(skillId);
    if (ok) {
      onSkillsChanged?.();
    }
  };

  const noticeText = notice
    ? notice === "saved"
      ? tp("skills.savedNotice")
      : notice === "deleted"
        ? tp("skills.deletedNotice")
        : notice.startsWith("imported:")
          ? tp("skills.importSuccess", {
              count: Number(notice.split(":")[1] ?? 0),
            })
          : null
    : null;

  useEffect(() => {
    if (open) {
      clearFeedback();
      void refresh();
    }
  }, [open, clearFeedback, refresh]);

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={tp("skills.title")}
      subtitle={tp("skills.subtitle")}
      widthClass="w-full sm:w-[600px]"
    >
      <div className="flex flex-col gap-3.5">
        {/* Top Action Bar */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-1.5">
            <Button
              size="xs"
              variant="accent"
              onClick={() => openEditor(createBlankSkillDraft(), true)}
            >
              <Plus className="h-3 w-3" />
              {tp("skills.newSkill")}
            </Button>
            <Button
              size="xs"
              variant="outline"
              onClick={() => setShowImportExport((v) => !v)}
            >
              <Upload className="h-3 w-3" />
              {tp("skills.importExport")}
            </Button>
          </div>
          <Button
            size="xs"
            variant="outline"
            disabled={loading}
            onClick={() => void refresh()}
          >
            <RefreshCw
              className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"}
            />
            {tp("skills.refresh")}
          </Button>
        </div>

        {noticeText && (
          <div
            role="status"
            className="flex items-center gap-2 rounded-xl border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-3 py-2 text-xs text-accent-emerald"
          >
            <Check className="h-3.5 w-3.5 shrink-0" />
            <span>{noticeText}</span>
          </div>
        )}

        {(error || formError) && (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-xl border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose"
          >
            <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
            <span>{formError ?? error}</span>
          </div>
        )}

        {/* Import / Export Panel */}
        {showImportExport && (
          <div className="rounded-xl border border-hairline bg-subtle/40 p-3 space-y-2.5 text-xs">
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                size="xs"
                variant="outline"
                disabled={skills.length === 0}
                onClick={() =>
                  triggerTextDownload(
                    exportSkillsToJson(skills),
                    "noexp-skills.json",
                    "application/json;charset=utf-8",
                  )
                }
              >
                <Download className="h-3 w-3" />
                {tp("skills.exportJson")}
              </Button>
              <Button
                size="xs"
                variant="outline"
                disabled={skills.length === 0}
                onClick={() =>
                  triggerTextDownload(
                    exportSkillsToMarkdown(skills),
                    "noexp-skills.md",
                    "text/markdown;charset=utf-8",
                  )
                }
              >
                <FileText className="h-3 w-3" />
                {tp("skills.exportMarkdown")}
              </Button>
            </div>
            <div className="space-y-1.5">
              <label
                htmlFor="skills-import-textarea"
                className="font-medium text-ink-primary"
              >
                {tp("skills.importLabel")}
              </label>
              <textarea
                id="skills-import-textarea"
                rows={4}
                value={importText}
                onChange={(e) => setImportText(e.target.value)}
                placeholder={tp("skills.importPlaceholder")}
                className="w-full rounded-lg border border-hairline bg-surface p-2 font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
              />
              <div className="flex justify-end gap-1.5">
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={() => setShowImportExport(false)}
                >
                  {tp("skills.cancelButton")}
                </Button>
                <Button
                  size="xs"
                  variant="accent"
                  disabled={saving || !importText.trim()}
                  onClick={() => void handleImport()}
                >
                  {tp("skills.importAction")}
                </Button>
              </div>
            </div>
          </div>
        )}

        {/* Create / Edit Form */}
        {editingDraft ? (
          <div className="rounded-xl border border-accent-warm/35 bg-surface p-3.5 space-y-2.5 text-xs">
            <div className="font-semibold text-ink-primary">
              {isNewDraft
                ? tp("skills.editorNewTitle")
                : tp("skills.editorEditTitle")}
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <label className="space-y-1">
                <span className="text-ink-secondary">
                  {tp("skills.fieldTitle")}
                </span>
                <input
                  type="text"
                  value={editingDraft.title}
                  onChange={(e) =>
                    setEditingDraft({ ...editingDraft, title: e.target.value })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                />
              </label>

              <label className="space-y-1">
                <span className="text-ink-secondary">
                  {tp("skills.fieldSubtitle")}
                </span>
                <input
                  type="text"
                  value={editingDraft.subtitle}
                  onChange={(e) =>
                    setEditingDraft({
                      ...editingDraft,
                      subtitle: e.target.value,
                    })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                />
              </label>

              <label className="space-y-1">
                <span className="text-ink-secondary">
                  {tp("skills.fieldCategory")}
                </span>
                <select
                  value={editingDraft.category}
                  onChange={(e) =>
                    setEditingDraft({
                      ...editingDraft,
                      category: e.target.value as SkillCategory,
                    })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                >
                  {EDITABLE_SKILL_CATEGORIES.map((c) => (
                    <option key={c} value={c}>
                      {tp(`skills.category.${c}` as TranslationKey)}
                    </option>
                  ))}
                </select>
              </label>

              <label className="space-y-1">
                <span className="text-ink-secondary">
                  {tp("skills.fieldVersion")}
                </span>
                <input
                  type="text"
                  value={editingDraft.version}
                  onChange={(e) =>
                    setEditingDraft({
                      ...editingDraft,
                      version: e.target.value,
                    })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 font-mono text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                />
              </label>

              <label className="space-y-1 sm:col-span-2">
                <span className="text-ink-secondary">
                  {tp("skills.fieldRole")}
                </span>
                <select
                  value={editingDraft.recommendedRole ?? ""}
                  onChange={(e) =>
                    setEditingDraft({
                      ...editingDraft,
                      recommendedRole: e.target.value || null,
                    })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                >
                  <option value="">{tp("schedules.fieldRoleNone")}</option>
                  {SPECIALIST_ROLE_IDS.map((roleId) => (
                    <option key={roleId} value={roleId}>
                      {tp(`schedules.role.${roleId}` as TranslationKey)}
                    </option>
                  ))}
                </select>
              </label>
            </div>

            <div className="space-y-1">
              <span className="text-ink-secondary">
                {tp("skills.fieldTags")}
              </span>
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  value={tagInput}
                  onChange={(e) => setTagInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !isImeComposing(e)) {
                      e.preventDefault();
                      handleAddTag();
                    }
                  }}
                  placeholder={tp("skills.fieldTagPlaceholder")}
                  className="h-7 flex-1 rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                />
                <Button size="xs" variant="outline" onClick={handleAddTag}>
                  <Plus className="h-3 w-3" />
                </Button>
              </div>
              {editingDraft.tags.length > 0 && (
                <div className="flex flex-wrap gap-1 pt-1">
                  {editingDraft.tags.map((tag) => (
                    <Badge key={tag} variant="neutral" className="gap-1">
                      <span>#{tag}</span>
                      <button
                        type="button"
                        onClick={() =>
                          setEditingDraft({
                            ...editingDraft,
                            tags: editingDraft.tags.filter((t) => t !== tag),
                          })
                        }
                      >
                        <X className="h-2.5 w-2.5" />
                      </button>
                    </Badge>
                  ))}
                </div>
              )}
            </div>

            <label className="block space-y-1">
              <span className="text-ink-secondary">
                {tp("skills.fieldChecklist")}
              </span>
              <textarea
                rows={3}
                value={checklistText}
                onChange={(e) => setChecklistText(e.target.value)}
                className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
              />
            </label>

            <label className="block space-y-1">
              <span className="text-ink-secondary">
                {tp("skills.fieldPrompt")}
              </span>
              <textarea
                rows={5}
                value={editingDraft.systemPrompt}
                onChange={(e) =>
                  setEditingDraft({
                    ...editingDraft,
                    systemPrompt: e.target.value,
                  })
                }
                className="w-full rounded-lg border border-hairline bg-elevated p-2 font-mono text-[11.5px] text-ink-primary focus:border-accent-warm focus:outline-none"
              />
            </label>

            <div className="flex justify-end gap-1.5 pt-1">
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  setEditingDraft(null);
                  setFormError(null);
                }}
              >
                {tp("skills.cancelButton")}
              </Button>
              <Button
                size="sm"
                variant="accent"
                disabled={saving}
                onClick={() => void handleSaveDraft()}
              >
                {tp("skills.saveButton")}
              </Button>
            </div>
          </div>
        ) : (
          <>
            {/* Search & Category/Tag Filters */}
            <div className="space-y-2 rounded-xl border border-hairline bg-subtle/40 p-2.5">
              <div className="relative">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-muted" />
                <input
                  type="text"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder={tp("skills.searchPlaceholder")}
                  className="h-7 w-full rounded-lg border border-hairline bg-surface pl-8 pr-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
                />
              </div>

              <div className="flex flex-wrap items-center gap-1">
                {SKILL_CATEGORIES.map((cat) => (
                  <button
                    key={cat}
                    type="button"
                    onClick={() => setCategoryFilter(cat)}
                    className={`rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                      categoryFilter === cat
                        ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                        : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
                    }`}
                  >
                    {tp(`skills.category.${cat}` as TranslationKey)}
                  </button>
                ))}
              </div>

              {allTags.length > 0 && (
                <div className="flex flex-wrap items-center gap-1">
                  {allTags.map((tag) => (
                    <button
                      key={tag}
                      type="button"
                      onClick={() =>
                        setTagFilter(tagFilter === tag ? null : tag)
                      }
                      className={`rounded-md border px-1.5 py-0.5 font-mono text-[10.5px] transition-colors ${
                        tagFilter === tag
                          ? "border-accent-cool/50 bg-[var(--accent-cool-soft)] text-accent-cool"
                          : "border-hairline bg-surface text-ink-muted hover:text-ink-primary"
                      }`}
                    >
                      #{tag}
                    </button>
                  ))}
                </div>
              )}
            </div>

            {/* Skills List */}
            {filteredSkills.length === 0 && !loading ? (
              <div className="rounded-xl border border-dashed border-hairline py-8 text-center text-xs text-ink-muted">
                {tp("skills.empty")}
              </div>
            ) : (
              <div className="space-y-2.5">
                {filteredSkills.map((skill) => {
                  const isApplied = activeSkillId === skill.id;
                  return (
                    <div
                      key={skill.id}
                      data-skill-id={skill.id}
                      className={`rounded-xl border p-3 text-xs space-y-2 ${
                        isApplied
                          ? "border-accent-warm/50 bg-elevated/70"
                          : "border-hairline bg-surface"
                      }`}
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <Sparkles className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                            <span className="font-semibold text-ink-primary">
                              {skill.title}
                            </span>
                            <Badge variant="cool">
                              {tp(`skills.category.${skill.category}` as TranslationKey)}
                            </Badge>
                            <Badge variant="neutral">v{skill.version}</Badge>
                            {skill.recommendedRole && (
                              <Badge variant="emerald">
                                {tp("skills.recommendedRole", {
                                  role: skill.recommendedRole,
                                })}
                              </Badge>
                            )}
                          </div>
                          {skill.subtitle && (
                            <p className="mt-1 text-ink-secondary">
                              {skill.subtitle}
                            </p>
                          )}
                        </div>
                        <span className="shrink-0 font-mono text-[10.5px] text-ink-muted tabular-nums">
                          {tp("skills.usageCount", { count: skill.usageCount })}
                        </span>
                      </div>

                      {skill.tags.length > 0 && (
                        <div className="flex flex-wrap gap-1">
                          {skill.tags.map((tag) => (
                            <Badge key={tag} variant="neutral">
                              #{tag}
                            </Badge>
                          ))}
                        </div>
                      )}

                      {skill.checklist.length > 0 && (
                        <div className="rounded-lg border border-hairline bg-subtle/40 px-2.5 py-1.5 space-y-0.5">
                          <div className="flex items-center gap-1 text-[10.5px] font-medium text-ink-muted">
                            <ListChecks className="h-3 w-3" />
                            <span>
                              {tp("skills.checklistTitle", {
                                count: skill.checklist.length,
                              })}
                            </span>
                          </div>
                          <ul className="list-disc pl-4 text-[11px] text-ink-secondary space-y-0.5">
                            {skill.checklist.slice(0, 4).map((item, i) => (
                              <li key={i}>{item}</li>
                            ))}
                          </ul>
                        </div>
                      )}

                      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
                        <div className="flex items-center gap-1">
                          {onApplySkill && (
                            <Button
                              size="xs"
                              variant={isApplied ? "outline" : "accent"}
                              onClick={() => onApplySkill(skill)}
                            >
                              {tp("skills.applyButton")}
                            </Button>
                          )}
                          <Button
                            size="xs"
                            variant="ghost"
                            onClick={() =>
                              openEditor(duplicateSkillAsCustom(skill), true)
                            }
                          >
                            <Copy className="h-3 w-3" />
                            {tp("skills.duplicateButton")}
                          </Button>
                        </div>

                        <div className="flex items-center gap-1">
                          <Button
                            size="xs"
                            variant="ghost"
                            onClick={() => openEditor(skill, false)}
                          >
                            <Pencil className="h-3 w-3" />
                            {tp("skills.editButton")}
                          </Button>
                          <Button
                            size="xs"
                            variant="ghost"
                            disabled={saving}
                            onClick={() => void handleDeleteSkill(skill.id)}
                          >
                            <Trash2 className="h-3 w-3 text-accent-rose" />
                            {tp("skills.deleteButton")}
                          </Button>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </>
        )}
      </div>
    </Drawer>
  );
}
