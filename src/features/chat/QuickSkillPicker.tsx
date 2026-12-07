/**
 * 职责：底部编辑栏权限模式切换胶囊（`PermissionModePill`）与快捷技能挂载/注入选择器（`QuickSkillPicker`）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/core/permissionHelpers`、`@/core/skillHelpers` 与 `@/ui/primitives`。
 * 核心不变量/约束：弹层通过 `useDismissPopover` 在外部点击、`Escape` 与父级遮罩打开时自动收起；零 `as` 断言。
 */
import { useMemo, useRef, useState } from "react";
import { ChevronDown, Shield, Sparkles } from "lucide-react";
import type { PermissionMode, Skill } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { PERMISSION_MODE_ORDER } from "@/core/permissionHelpers";
import { matchesSkillQuery } from "@/core/skillHelpers";
import { isImeComposing } from "@/ui/ime";
import { Tooltip, useDismissPopover } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface PermissionModePillProps {
  mode: PermissionMode;
  onChange?: (mode: PermissionMode) => void;
  dismissSignal?: boolean;
}

export function PermissionModePill({ mode, onChange, dismissSignal = false }: PermissionModePillProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  useDismissPopover(open, () => setOpen(false), wrapRef, dismissSignal);
  const openBelow =
    typeof window !== "undefined" &&
    wrapRef.current !== null &&
    wrapRef.current.getBoundingClientRect().top < window.innerHeight * 0.48;

  return (
    <div ref={wrapRef} className="relative">
      <Tooltip label={t("perm.cycleTooltip", { mode: t(`perm.mode.${mode}`) })} side="top">
        <button type="button" data-testid="permission-mode-pill" data-permission-mode={mode}
          aria-expanded={open} disabled={!onChange} onClick={() => setOpen((v) => !v)}
          className={cn(
            "inline-flex items-center gap-1 h-7 px-2 rounded-lg text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            mode === "plan"
              ? "bg-[var(--accent-cool-soft)] text-accent-cool"
              : mode === "yolo"
                ? "bg-[var(--accent-rose-soft)] text-accent-rose"
                : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
          )}
        >
          <Shield className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} />
          <span>{t(`perm.mode.${mode}`)}</span>
          <ChevronDown className="h-3 w-3 opacity-60 shrink-0" />
        </button>
      </Tooltip>
      {open && (
        <div
          className={cn(
            "fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:left-0 sm:z-30 sm:w-64 max-w-[calc(100vw-24px)] rounded-xl border border-hairline bg-surface p-1.5 shadow-popover space-y-1",
            openBelow ? "sm:bottom-auto sm:top-9" : "sm:top-auto sm:bottom-9",
          )}
        >
          <div className="flex items-center justify-between px-2 py-1 text-[10.5px] font-semibold text-ink-muted">
            <span>{t("perm.selectorTitle")}</span><span className="font-mono">{t("perm.shiftTabHint")}</span>
          </div>
          {PERMISSION_MODE_ORDER.map((m) => (
            <button key={m} type="button" onClick={() => { onChange?.(m); setOpen(false); }}
              className={cn("w-full rounded-lg px-2 py-1.5 text-left transition-colors", m === mode ? "bg-elevated text-ink-primary border border-accent-warm/40" : "hover:bg-subtle text-ink-secondary")}>
              <div className="text-[11.5px] font-medium text-ink-primary">{t(`perm.mode.${m}`)}</div>
              <div className="text-[10px] text-ink-muted leading-snug">{t(`perm.desc.${m}`)}</div>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export interface QuickSkillPickerProps {
  presets: Skill[];
  onApplySkill: (skill: Skill, injectChecklist: boolean) => void;
  onOpenSkillsDrawer?: () => void;
  dismissSignal?: boolean;
}

export function QuickSkillPicker({ presets, onApplySkill, onOpenSkillsDrawer, dismissSignal = false }: QuickSkillPickerProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const wrapRef = useRef<HTMLDivElement>(null);
  useDismissPopover(open, () => setOpen(false), wrapRef, dismissSignal);
  const openBelow =
    typeof window !== "undefined" &&
    wrapRef.current !== null &&
    wrapRef.current.getBoundingClientRect().top < window.innerHeight * 0.48;

  const filteredSkills = useMemo(() => presets.filter((p) => matchesSkillQuery(p, filter)), [presets, filter]);
  if (presets.length === 0) return null;

  const handleSelect = (skill: Skill, inject: boolean) => {
    onApplySkill(skill, inject);
    setOpen(false);
    setFilter("");
  };

  return (
    <div ref={wrapRef} className="relative">
      <button type="button" data-testid="composer-skill-trigger" aria-label={t("composerSkill.button")}
        aria-expanded={open} onClick={() => setOpen((v) => !v)}
        className={cn(
          "inline-flex items-center gap-1 h-7 px-2 rounded-lg text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
          open
            ? "bg-subtle text-ink-primary"
            : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
        )}
      >
        <Sparkles className="h-3.5 w-3.5" />
        <span className="hidden min-[440px]:inline">{t("composerSkill.button")}</span>
      </button>

      {open && (
        <div
          data-testid="composer-skill-picker"
          className={cn(
            "fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:left-0 sm:z-30 sm:w-72 max-w-[calc(100vw-24px)] rounded-xl border border-hairline bg-surface p-2 shadow-popover space-y-1.5",
            openBelow ? "sm:bottom-auto sm:top-9" : "sm:top-auto sm:bottom-9",
          )}
        >
          <div className="flex items-center justify-between gap-1.5 px-1">
            <span className="text-[11px] font-semibold text-ink-primary">{t("composerSkill.title")}</span>
            {onOpenSkillsDrawer && (
              <button type="button" onClick={() => { setOpen(false); onOpenSkillsDrawer(); }} className="text-[10.5px] text-accent-cool hover:underline">
                {t("skills.title")}
              </button>
            )}
          </div>
          <input type="text" value={filter} onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => { if (!isImeComposing(e) && e.key === "Escape") { e.stopPropagation(); setOpen(false); } }}
            placeholder={t("composerSkill.searchPlaceholder")}
            className="h-7 w-full rounded-lg border border-hairline bg-elevated px-2 text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none" />
          <div className="max-h-48 overflow-y-auto space-y-1">
            {filteredSkills.length === 0 ? (
              <div className="py-2 text-center text-[11px] text-ink-muted">{t("composerSkill.empty")}</div>
            ) : (
              filteredSkills.map((skill) => (
                <div key={skill.id} className="rounded-lg border border-hairline bg-elevated/50 p-1.5 text-[11px] space-y-1">
                  <div className="flex items-center justify-between gap-1">
                    <span className="font-medium text-ink-primary truncate">{skill.title}</span>
                    <span className="font-mono text-[9.5px] text-ink-muted shrink-0">v{skill.version}</span>
                  </div>
                  <div className="flex items-center gap-1">
                    <button type="button" onClick={() => handleSelect(skill, true)} className="rounded bg-[var(--accent-warm-soft)] px-1.5 py-0.5 text-[10px] font-medium text-accent-warm hover:opacity-90">
                      {t("composerSkill.applyAndInject")}
                    </button>
                    <button type="button" onClick={() => handleSelect(skill, false)} className="rounded border border-hairline px-1.5 py-0.5 text-[10px] text-ink-secondary hover:text-ink-primary">
                      {t("composerSkill.mountOnly")}
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
}
