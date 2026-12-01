import { useEffect, useMemo, useRef, useState } from "react";
import { Shield, Sparkles } from "lucide-react";
import type { PermissionMode, ScenarioPreset } from "@/core/bindings";
import { translatePreset, useI18n, type TranslationKey } from "@/core/i18n";
import { PERMISSION_MODE_ORDER } from "@/core/permissionHelpers";
import { isImeComposing } from "@/ui/ime";
import { Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export function resolveQuickSkillDisplayTitle(
  skill: ScenarioPreset,
  t: (key: TranslationKey, vars?: Record<string, string | number>) => string,
): string {
  return translatePreset(skill, t).title;
}

export interface PermissionModePillProps {
  mode: PermissionMode;
  onChange?: (mode: PermissionMode) => void;
  dismissSignal?: boolean;
}

export function PermissionModePill({
  mode,
  onChange,
  dismissSignal = false,
}: PermissionModePillProps) {
  const { t: tr } = useI18n();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (dismissSignal && open) {
      setOpen(false);
    }
  }, [dismissSignal, open]);

  useEffect(() => {
    if (!open) return;
    const onDocMouseDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocMouseDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open]);

  return (
    <div ref={wrapRef} className="relative">
      <Tooltip
        label={tr("perm.cycleTooltip", { mode: tr(`perm.mode.${mode}`) })}
        side="top"
      >
        <button
          type="button"
          data-testid="permission-mode-pill"
          data-permission-mode={mode}
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
          className={cn(
            "inline-flex items-center gap-1 h-7 px-2 rounded-lg text-[11px] font-medium border transition-colors",
            mode === "plan"
              ? "bg-[var(--accent-cool-soft)] text-accent-cool border-accent-cool/40"
              : mode === "auto_edit"
                ? "bg-[var(--accent-emerald-soft)] text-accent-emerald border-accent-emerald/40"
                : mode === "auto"
                  ? "bg-[var(--accent-rose-soft)] text-accent-rose border-accent-rose/40"
                  : "bg-[var(--accent-warm-soft)] text-accent-warm border-accent-warm/40",
          )}
        >
          <Shield className="h-3 w-3 shrink-0" />
          <span>{tr(`perm.mode.${mode}`)}</span>
        </button>
      </Tooltip>
      {open && (
        <div className="fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:bottom-9 sm:left-0 sm:z-30 sm:w-64 max-w-[calc(100vw-24px)] rounded-xl border border-hairline bg-surface p-1.5 shadow-popover space-y-1">
          <div className="flex items-center justify-between px-2 py-1 text-[10.5px] font-semibold text-ink-muted">
            <span>{tr("perm.selectorTitle")}</span>
            <span className="font-mono">{tr("perm.shiftTabHint")}</span>
          </div>
          {PERMISSION_MODE_ORDER.map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => {
                onChange?.(m);
                setOpen(false);
              }}
              className={cn(
                "w-full rounded-lg px-2 py-1.5 text-left transition-colors",
                m === mode
                  ? "bg-elevated text-ink-primary border border-accent-warm/40"
                  : "hover:bg-subtle text-ink-secondary",
              )}
            >
              <div className="text-[11.5px] font-medium text-ink-primary">
                {tr(`perm.mode.${m}`)}
              </div>
              <div className="text-[10px] text-ink-muted leading-snug">
                {tr(`perm.desc.${m}`)}
              </div>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export interface QuickSkillPickerProps {
  presets: ScenarioPreset[];
  onApplySkill: (skill: ScenarioPreset, injectChecklist: boolean) => void;
  onOpenSkillsDrawer?: () => void;
  dismissSignal?: boolean;
}

export function QuickSkillPicker({
  presets,
  onApplySkill,
  onOpenSkillsDrawer,
  dismissSignal = false,
}: QuickSkillPickerProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (dismissSignal && open) {
      setOpen(false);
    }
  }, [dismissSignal, open]);

  useEffect(() => {
    if (!open) return;
    const onDocMouseDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocMouseDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open]);

  const filteredSkills = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return presets;
    return presets.filter((p) => {
      const loc = translatePreset(p, t);
      return [p.title, p.subtitle, loc.title, loc.subtitle, p.category, ...p.tags].some(
        (s) => s.toLowerCase().includes(q),
      );
    });
  }, [presets, filter, t]);

  if (presets.length === 0) return null;

  const handleSelect = (skill: ScenarioPreset, inject: boolean) => {
    onApplySkill(skill, inject);
    setOpen(false);
    setFilter("");
  };

  return (
    <div ref={wrapRef} className="relative">
      <button
        type="button"
        data-testid="composer-skill-trigger"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className={cn(
          "inline-flex items-center gap-1 h-7 px-2 rounded-lg text-[11.5px] font-medium border transition-colors",
          open
            ? "bg-[var(--accent-warm-soft)] text-accent-warm border-accent-warm/40"
            : "bg-elevated/60 text-ink-secondary border-hairline hover:text-ink-primary",
        )}
      >
        <Sparkles className="h-3.5 w-3.5 text-accent-warm" />
        <span className="hidden min-[440px]:inline">
          {t("composerSkill.button")}
        </span>
      </button>

      {open && (
        <div
          data-testid="composer-skill-picker"
          className="fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:bottom-9 sm:left-0 sm:z-30 sm:w-72 max-w-[calc(100vw-24px)] rounded-xl border border-hairline bg-surface p-2 shadow-popover space-y-1.5"
        >
          <div className="flex items-center justify-between gap-1.5 px-1">
            <span className="text-[11px] font-semibold text-ink-primary">
              {t("composerSkill.title")}
            </span>
            {onOpenSkillsDrawer && (
              <button
                type="button"
                onClick={() => {
                  setOpen(false);
                  onOpenSkillsDrawer();
                }}
                className="text-[10.5px] text-accent-cool hover:underline"
              >
                {t("skills.title")}
              </button>
            )}
          </div>
          <input
            type="text"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => {
              if (isImeComposing(e)) return;
              if (e.key === "Escape") {
                e.stopPropagation();
                setOpen(false);
              }
            }}
            placeholder={t("composerSkill.searchPlaceholder")}
            className="h-7 w-full rounded-lg border border-hairline bg-elevated px-2 text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
          />
          <div className="max-h-48 overflow-y-auto space-y-1">
            {filteredSkills.length === 0 ? (
              <div className="py-2 text-center text-[11px] text-ink-muted">
                {t("composerSkill.empty")}
              </div>
            ) : (
              filteredSkills.map((skill) => (
                <div
                  key={skill.id}
                  className="rounded-lg border border-hairline bg-elevated/50 p-1.5 text-[11px] space-y-1"
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="font-medium text-ink-primary truncate">
                      {resolveQuickSkillDisplayTitle(skill, t)}
                    </span>
                    <span className="font-mono text-[9.5px] text-ink-muted shrink-0">
                      v{skill.version}
                    </span>
                  </div>
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      onClick={() => handleSelect(skill, true)}
                      className="rounded bg-[var(--accent-warm-soft)] px-1.5 py-0.5 text-[10px] font-medium text-accent-warm hover:opacity-90"
                    >
                      {t("composerSkill.applyAndInject")}
                    </button>
                    <button
                      type="button"
                      onClick={() => handleSelect(skill, false)}
                      className="rounded border border-hairline px-1.5 py-0.5 text-[10px] text-ink-secondary hover:text-ink-primary"
                    >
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
