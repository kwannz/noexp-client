import { useState } from "react";
import {
  Check,
  Compass,
  FileEdit,
  Plus,
  ShieldAlert,
  ShieldCheck,
  X,
  Zap,
} from "lucide-react";
import type { GlobalConfig, PermissionMode } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { PERMISSION_MODE_ORDER } from "@/core/permissionHelpers";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Switch } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export const QUICK_ALLOW_PREFIXES: readonly string[] = [
  "pnpm test:*",
  "cargo test:*",
  "git status:*",
];

/**
 * Normalizes a user-entered command prefix into Claude Code-style `<prefix>:*` form.
 * Rejects empty inputs, bare wildcards, or shell chaining/redirection metacharacters.
 */
export function normalizeCommandPrefix(raw: string): string | null {
  const collapsed = raw.trim().replace(/\s+/g, " ");
  if (!collapsed || collapsed.length > 120) return null;
  if (/[;|&><$`\r\n]/.test(collapsed)) return null;

  const base = collapsed.endsWith(":*")
    ? collapsed.slice(0, -2).trim()
    : collapsed.replace(/\*+$/, "").trim();
  if (!base || base === ":" || base === "*") return null;

  return `${base}:*`;
}

export function addCommandPrefix(
  list: readonly string[],
  raw: string,
): { next: string[]; added: string | null } {
  const normalized = normalizeCommandPrefix(raw);
  if (!normalized) {
    return { next: [...list], added: null };
  }
  const lower = normalized.toLowerCase();
  if (list.some((item) => item.toLowerCase() === lower)) {
    return { next: [...list], added: null };
  }
  return { next: [...list, normalized], added: normalized };
}

export function removeCommandPrefix(
  list: readonly string[],
  prefix: string,
): string[] {
  return list.filter((item) => item !== prefix);
}

export interface PermissionsSectionProps {
  draft: Pick<
    GlobalConfig,
    | "defaultPermissionMode"
    | "strictGrounding"
    | "commandAllowPrefixes"
    | "commandDenyPrefixes"
  >;
  onChange: (
    patch: Partial<
      Pick<
        GlobalConfig,
        | "defaultPermissionMode"
        | "strictGrounding"
        | "commandAllowPrefixes"
        | "commandDenyPrefixes"
      >
    >,
  ) => void;
  className?: string;
}

const MODE_META: Record<
  PermissionMode,
  { icon: typeof ShieldCheck; accentClass: string }
> = {
  plan: {
    icon: Compass,
    accentClass: "border-accent-cool/45 bg-[var(--accent-cool-soft)]/70",
  },
  supervised: {
    icon: ShieldCheck,
    accentClass: "border-accent-warm/45 bg-[var(--accent-warm-soft)]/70",
  },
  auto_edit: {
    icon: FileEdit,
    accentClass: "border-accent-emerald/45 bg-[var(--accent-emerald-soft)]/70",
  },
  auto: {
    icon: Zap,
    accentClass: "border-accent-rose/45 bg-[var(--accent-rose-soft)]/70",
  },
};

export function PermissionsSection({
  draft,
  onChange,
  className,
}: PermissionsSectionProps) {
  const { t: tr } = useI18n();
  const [allowInput, setAllowInput] = useState("");
  const [denyInput, setDenyInput] = useState("");

  const allowList = draft.commandAllowPrefixes ?? [];
  const denyList = draft.commandDenyPrefixes ?? [];

  const handleAddAllow = (rawValue = allowInput) => {
    const { next, added } = addCommandPrefix(allowList, rawValue);
    if (added) {
      onChange({ commandAllowPrefixes: next });
      if (rawValue === allowInput) setAllowInput("");
    }
  };

  const handleAddDeny = () => {
    const { next, added } = addCommandPrefix(denyList, denyInput);
    if (added) {
      onChange({ commandDenyPrefixes: next });
      setDenyInput("");
    }
  };

  return (
    <section
      data-testid="permissions-settings-section"
      className={cn(
        "rounded-xl border border-hairline bg-elevated/40 p-4 space-y-4",
        className,
      )}
    >
      <div className="space-y-0.5">
        <div className="flex items-center gap-2">
          <ShieldCheck className="h-4 w-4 text-accent-warm" />
          <h3 className="text-[13.5px] font-semibold text-ink-primary">
            {tr("permSettings.title")}
          </h3>
        </div>
        <p className="text-[11.5px] text-ink-muted leading-relaxed">
          {tr("permSettings.subtitle")}
        </p>
      </div>

      {/* Default Permission Mode Cards */}
      <div className="space-y-2">
        <label className="block text-[12px] font-medium text-ink-secondary">
          {tr("permSettings.defaultModeLabel")}
        </label>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
          {PERMISSION_MODE_ORDER.map((mode) => {
            const Icon = MODE_META[mode].icon;
            const selected = draft.defaultPermissionMode === mode;
            return (
              <button
                key={mode}
                type="button"
                data-testid={`perm-default-mode-${mode}`}
                aria-pressed={selected}
                onClick={() => onChange({ defaultPermissionMode: mode })}
                className={cn(
                  "flex items-start gap-2.5 rounded-lg border p-2.5 text-left transition-all",
                  selected
                    ? MODE_META[mode].accentClass
                    : "border-hairline bg-surface hover:border-strong",
                )}
              >
                <Icon className="h-4 w-4 mt-0.5 shrink-0 text-ink-primary" />
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-[12px] font-semibold text-ink-primary">
                      {tr(`perm.mode.${mode}`)}
                    </span>
                    {selected && <Check className="h-3.5 w-3.5 text-ink-primary" />}
                  </div>
                  <p className="text-[11px] leading-snug text-ink-secondary">
                    {tr(`perm.desc.${mode}`)}
                  </p>
                </div>
              </button>
            );
          })}
        </div>
      </div>

      {/* Strict Grounding Switch */}
      <div className="flex items-start justify-between gap-3 rounded-lg border border-hairline bg-surface px-3 py-2.5">
        <div className="space-y-0.5 min-w-0">
          <div className="text-[12.5px] font-medium text-ink-primary">
            {tr("permSettings.strictGroundingTitle")}
          </div>
          <p className="text-[11px] leading-relaxed text-ink-muted">
            {tr("permSettings.strictGroundingDesc")}
          </p>
        </div>
        <Switch
          checked={Boolean(draft.strictGrounding)}
          onCheckedChange={(checked) => onChange({ strictGrounding: checked })}
          label={tr("permSettings.strictGroundingTitle")}
        />
      </div>

      {/* Allowed Command Prefixes */}
      <div className="space-y-2">
        <label className="block text-[12px] font-medium text-ink-secondary">
          {tr("permSettings.allowPrefixesLabel")}
        </label>
        <div className="flex items-center gap-2">
          <input
            type="text"
            data-testid="perm-allow-prefix-input"
            value={allowInput}
            onChange={(e) => setAllowInput(e.target.value)}
            onKeyDown={(e) => {
              if (isImeComposing(e)) return;
              if (e.key === "Enter") {
                e.preventDefault();
                handleAddAllow();
              }
            }}
            placeholder={tr("permSettings.prefixPlaceholder")}
            className="flex-1 min-w-0 h-8 rounded-lg border border-hairline bg-surface px-2.5 font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
          />
          <Button
            type="button"
            variant="outline"
            size="sm"
            data-testid="perm-allow-prefix-add"
            disabled={!normalizeCommandPrefix(allowInput)}
            onClick={() => handleAddAllow()}
          >
            <Plus className="h-3.5 w-3.5" />
            <span>{tr("permSettings.addPrefix")}</span>
          </Button>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {QUICK_ALLOW_PREFIXES.map((chip) => {
            const exists = allowList.some(
              (item) => item.toLowerCase() === chip.toLowerCase(),
            );
            return (
              <button
                key={chip}
                type="button"
                disabled={exists}
                onClick={() => handleAddAllow(chip)}
                className="rounded-md border border-hairline bg-surface px-2 py-0.5 font-mono text-[10.5px] text-ink-secondary hover:border-accent-emerald/50 hover:text-accent-emerald disabled:opacity-40 transition-colors"
              >
                + {chip}
              </button>
            );
          })}
        </div>

        {allowList.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-0.5">
            {allowList.map((prefix) => (
              <Badge key={prefix} variant="emerald" className="font-mono gap-1.5 py-1">
                <span>{prefix}</span>
                <button
                  type="button"
                  aria-label={`Remove ${prefix}`}
                  onClick={() =>
                    onChange({
                      commandAllowPrefixes: removeCommandPrefix(allowList, prefix),
                    })
                  }
                  className="hover:opacity-70"
                >
                  <X className="h-3 w-3" />
                </button>
              </Badge>
            ))}
          </div>
        )}
      </div>

      {/* Denied Command Prefixes */}
      <div className="space-y-2">
        <label className="block text-[12px] font-medium text-ink-secondary">
          {tr("permSettings.denyPrefixesLabel")}
        </label>
        <div className="flex items-center gap-2">
          <input
            type="text"
            data-testid="perm-deny-prefix-input"
            value={denyInput}
            onChange={(e) => setDenyInput(e.target.value)}
            onKeyDown={(e) => {
              if (isImeComposing(e)) return;
              if (e.key === "Enter") {
                e.preventDefault();
                handleAddDeny();
              }
            }}
            placeholder={tr("permSettings.prefixPlaceholder")}
            className="flex-1 min-w-0 h-8 rounded-lg border border-hairline bg-surface px-2.5 font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-rose/50 focus:outline-none"
          />
          <Button
            type="button"
            variant="danger"
            size="sm"
            data-testid="perm-deny-prefix-add"
            disabled={!normalizeCommandPrefix(denyInput)}
            onClick={handleAddDeny}
          >
            <Plus className="h-3.5 w-3.5" />
            <span>{tr("permSettings.addPrefix")}</span>
          </Button>
        </div>

        {denyList.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-0.5">
            {denyList.map((prefix) => (
              <Badge key={prefix} variant="danger" className="font-mono gap-1.5 py-1">
                <span>{prefix}</span>
                <button
                  type="button"
                  aria-label={`Remove ${prefix}`}
                  onClick={() =>
                    onChange({
                      commandDenyPrefixes: removeCommandPrefix(denyList, prefix),
                    })
                  }
                  className="hover:opacity-70"
                >
                  <X className="h-3 w-3" />
                </button>
              </Badge>
            ))}
          </div>
        )}
      </div>

      {/* Precedence & Fixed-redline notice */}
      <div className="flex items-start gap-2 rounded-lg border border-hairline bg-surface/70 px-3 py-2 text-[11px] leading-relaxed text-ink-muted">
        <ShieldAlert className="h-3.5 w-3.5 mt-0.5 shrink-0 text-accent-warm" />
        <span>{tr("permSettings.precedenceNote")}</span>
      </div>
    </section>
  );
}
