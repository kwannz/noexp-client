/**
 * 职责：设置抽屉默认权限模式、严格凭据核验开关与命令允许/拒绝前缀白黑名单编辑区。
 * 边界与依赖：归属 `src/features/settings/`，依赖 `@/core/permissionHelpers`、`@/ui/ime` 与 `@/ui/primitives`。
 * 核心不变量/约束：命令前缀统一归一化为 `<prefix>:*` 并拒绝链式/重定向元字符；拒绝规则优先级高于允许规则。
 */
import { useState, type ReactNode } from "react";
import { Check, Compass, Plus, ShieldAlert, ShieldCheck, X, Zap } from "lucide-react";
import type { GlobalConfig, PermissionMode } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { PERMISSION_MODE_ORDER } from "@/core/permissionHelpers";
import { isImeComposing } from "@/ui/ime";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Switch } from "@/ui/primitives";
import { cn } from "@/ui/utils";

const QUICK_ALLOW_PREFIXES: readonly string[] = ["pnpm test:*", "cargo test:*", "git status:*"];

export function normalizeCommandPrefix(raw: string): string | null {
  const collapsed = raw.trim().replace(/\s+/g, " ");
  if (!collapsed || collapsed.length > 120 || /[;|&><$`\r\n]/.test(collapsed)) return null;
  const base = collapsed.endsWith(":*") ? collapsed.slice(0, -2).trim() : collapsed.replace(/\*+$/, "").trim();
  return !base || base === ":" || base === "*" ? null : `${base}:*`;
}

export function addCommandPrefix(list: readonly string[], raw: string): { next: string[]; added: string | null } {
  const normalized = normalizeCommandPrefix(raw);
  if (!normalized) return { next: [...list], added: null };
  const lower = normalized.toLowerCase();
  if (list.some((item) => item.toLowerCase() === lower)) return { next: [...list], added: null };
  return { next: [...list, normalized], added: normalized };
}

export function removeCommandPrefix(list: readonly string[], prefix: string): string[] {
  return list.filter((item) => item !== prefix);
}

type PermConfigSlice = Pick<GlobalConfig, "defaultPermissionMode" | "strictGrounding" | "commandAllowPrefixes" | "commandDenyPrefixes">;

export interface PermissionsSectionProps {
  draft: PermConfigSlice;
  onChange: (patch: Partial<PermConfigSlice>) => void;
  className?: string;
}

const MODE_META: Record<PermissionMode, { icon: typeof ShieldCheck; accentClass: string }> = {
  plan: { icon: Compass, accentClass: "border-accent-cool/45 bg-[var(--accent-cool-soft)]/70" },
  collaborate: { icon: ShieldCheck, accentClass: "border-accent-warm/45 bg-[var(--accent-warm-soft)]/70" },
  yolo: { icon: Zap, accentClass: "border-accent-rose/45 bg-[var(--accent-rose-soft)]/70" },
};

function PrefixListField({
  label, placeholder, addLabel, inputTestId, addTestId, list, tone, focusClass, quickChips, onAdd, onRemove,
}: {
  label: string;
  placeholder: string;
  addLabel: string;
  inputTestId: string;
  addTestId: string;
  list: readonly string[];
  tone: "allow" | "deny";
  focusClass: string;
  quickChips?: ReactNode;
  onAdd: (raw: string) => boolean;
  onRemove: (prefix: string) => void;
}) {
  const [input, setInput] = useState("");
  const submit = () => { if (onAdd(input)) setInput(""); };
  return (
    <div className="space-y-2">
      <label className="block text-[12px] font-medium text-ink-secondary">{label}</label>
      <div className="flex items-center gap-2">
        <input type="text" data-testid={inputTestId} value={input} onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => { if (!isImeComposing(e) && e.key === "Enter") { e.preventDefault(); submit(); } }}
          placeholder={placeholder}
          className={cn("flex-1 min-w-0 h-8 rounded-lg border border-hairline bg-surface px-2.5 font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none", focusClass)} />
        <Button type="button" variant={tone === "allow" ? "outline" : "danger"} size="sm" data-testid={addTestId}
          disabled={!normalizeCommandPrefix(input)} onClick={submit}>
          <Plus className="h-3.5 w-3.5" /><span>{addLabel}</span>
        </Button>
      </div>
      {quickChips}
      {list.length > 0 && (
        <div className="flex flex-wrap gap-1.5 pt-0.5">
          {list.map((prefix) => (
            <Badge key={prefix} variant={tone === "allow" ? "emerald" : "danger"} className="font-mono gap-1.5 py-1">
              <span>{prefix}</span>
              <button type="button" aria-label={`Remove ${prefix}`} onClick={() => onRemove(prefix)} className="hover:opacity-70">
                <X className="h-3 w-3" />
              </button>
            </Badge>
          ))}
        </div>
      )}
    </div>
  );
}

export function PermissionsSection({ draft, onChange, className }: PermissionsSectionProps) {
  const { t } = useI18n();
  const allowList = draft.commandAllowPrefixes ?? [];
  const denyList = draft.commandDenyPrefixes ?? [];

  const handleAddAllow = (rawValue: string): boolean => {
    const { next, added } = addCommandPrefix(allowList, rawValue);
    if (added) onChange({ commandAllowPrefixes: next });
    return Boolean(added);
  };

  return (
    <section data-testid="permissions-settings-section" className={cn("rounded-xl border border-hairline bg-elevated/40 p-4 space-y-4", className)}>
      <div className="space-y-0.5">
        <div className="flex items-center gap-2">
          <ShieldCheck className="h-4 w-4 text-accent-warm" />
          <h3 className="text-[13.5px] font-semibold text-ink-primary">{t("permSettings.title")}</h3>
        </div>
        <p className="text-[11.5px] text-ink-muted leading-relaxed">{t("permSettings.subtitle")}</p>
      </div>

      <div className="space-y-2">
        <label className="block text-[12px] font-medium text-ink-secondary">{t("permSettings.defaultModeLabel")}</label>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
          {PERMISSION_MODE_ORDER.map((mode) => {
            const Icon = MODE_META[mode].icon;
            const selected = draft.defaultPermissionMode === mode;
            return (
              <button key={mode} type="button" data-testid={`perm-default-mode-${mode}`} aria-pressed={selected}
                onClick={() => onChange({ defaultPermissionMode: mode })}
                className={cn(
                  "flex items-start gap-2.5 rounded-lg border p-2.5 text-left",
                  PRESS_TRANSITION,
                  selected ? MODE_META[mode].accentClass : "border-hairline bg-surface hover:border-strong",
                )}>
                <Icon className="h-4 w-4 mt-0.5 shrink-0 text-ink-primary" />
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-[12px] font-semibold text-ink-primary">{t(`perm.mode.${mode}`)}</span>
                    {selected && <Check className="h-3.5 w-3.5 text-ink-primary" />}
                  </div>
                  <p className="text-[11px] leading-snug text-ink-secondary">{t(`perm.desc.${mode}`)}</p>
                </div>
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex items-start justify-between gap-3 rounded-lg border border-hairline bg-surface px-3 py-2.5">
        <div className="space-y-0.5 min-w-0">
          <div className="text-[12.5px] font-medium text-ink-primary">{t("permSettings.strictGroundingTitle")}</div>
          <p className="text-[11px] leading-relaxed text-ink-muted">{t("permSettings.strictGroundingDesc")}</p>
        </div>
        <Switch checked={Boolean(draft.strictGrounding)} onCheckedChange={(checked) => onChange({ strictGrounding: checked })} label={t("permSettings.strictGroundingTitle")} />
      </div>

      <PrefixListField
        label={t("permSettings.allowPrefixesLabel")} placeholder={t("permSettings.prefixPlaceholder")} addLabel={t("permSettings.addPrefix")}
        inputTestId="perm-allow-prefix-input" addTestId="perm-allow-prefix-add" list={allowList} tone="allow" focusClass="focus:border-accent-warm/50"
        onAdd={handleAddAllow} onRemove={(prefix) => onChange({ commandAllowPrefixes: removeCommandPrefix(allowList, prefix) })}
        quickChips={
          <div className="flex flex-wrap items-center gap-1.5">
            {QUICK_ALLOW_PREFIXES.map((chip) => (
              <button key={chip} type="button" disabled={allowList.some((item) => item.toLowerCase() === chip.toLowerCase())}
                onClick={() => handleAddAllow(chip)}
                className="rounded-md border border-hairline bg-surface px-2 py-0.5 font-mono text-[10.5px] text-ink-secondary hover:border-accent-emerald/50 hover:text-accent-emerald disabled:opacity-40 transition-colors">
                + {chip}
              </button>
            ))}
          </div>
        } />

      <PrefixListField
        label={t("permSettings.denyPrefixesLabel")} placeholder={t("permSettings.prefixPlaceholder")} addLabel={t("permSettings.addPrefix")}
        inputTestId="perm-deny-prefix-input" addTestId="perm-deny-prefix-add" list={denyList} tone="deny" focusClass="focus:border-accent-rose/50"
        onAdd={(rawValue) => {
          const { next, added } = addCommandPrefix(denyList, rawValue);
          if (added) onChange({ commandDenyPrefixes: next });
          return Boolean(added);
        }}
        onRemove={(prefix) => onChange({ commandDenyPrefixes: removeCommandPrefix(denyList, prefix) })} />

      <div className="flex items-start gap-2 rounded-lg border border-hairline bg-surface/70 px-3 py-2 text-[11px] leading-relaxed text-ink-muted">
        <ShieldAlert className="h-3.5 w-3.5 mt-0.5 shrink-0 text-accent-warm" />
        <span>{t("permSettings.precedenceNote")}</span>
      </div>
    </section>
  );
}
