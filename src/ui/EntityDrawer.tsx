/**
 * 职责：跨管理抽屉复用的统一壳层（`EntityDrawer`）、筛选搜索栏（`FilterSearchBar`）、删除确认弹窗（`ConfirmDeleteModal`）与 IME 安全标签编辑器（`TagListInput`）。
 * 边界与依赖：位于 `src/ui/` 公共视图层，仅依赖 React、`lucide-react`、`@/core/errors`、`@/core/i18n` 与 `./{primitives,ime,utils}`，零 `features/` 依赖。
 * 核心不变量/约束：支持独立 `<Drawer>` 与聚合页签 `embedded` 双形态；所有输入回车严格经 `isImeComposing` 守卫；错误统一经 `describeErrorSummary` 呈现。
 */
import React, { useEffect, useRef, useState } from "react";
import { ArrowLeft, Plus, RefreshCw, Search, Tag, X } from "lucide-react";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Button, Dialog, Drawer, InlineNotice, useReturnFocus } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface EntityDrawerProps {
  open: boolean;
  onClose: () => void;
  title: string;
  subtitle?: string;
  widthClass?: string;
  embedded?: boolean;
  presentation?: "drawer" | "page";
  loading?: boolean;
  error?: unknown;
  formError?: string | null;
  notice?: React.ReactNode;
  onRefresh?: () => void | Promise<unknown>;
  toolbar?: React.ReactNode;
  children: React.ReactNode;
}

export function EntityDrawer({
  open,
  onClose,
  title,
  subtitle,
  widthClass = "w-full sm:w-[560px]",
  embedded = false,
  presentation = "drawer",
  loading = false,
  error = null,
  formError = null,
  notice = null,
  onRefresh,
  toolbar,
  children,
}: EntityDrawerProps) {
  const { t } = useI18n();
  const pageRef = useRef<HTMLElement>(null);
  useReturnFocus(open && presentation === "page", pageRef);
  useEffect(() => {
    if (!open || presentation !== "page") return;
    const frame = requestAnimationFrame(() => pageRef.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [open, presentation]);
  const refreshRef = useRef(onRefresh);
  refreshRef.current = onRefresh;

  useEffect(() => {
    if (open) void refreshRef.current?.();
  }, [open]);

  const errorText = formError || describeErrorSummary(error, t);
  const content = (
    <div className="space-y-3.5">
      {(toolbar || (onRefresh && (embedded || presentation === "page"))) && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-1.5">{toolbar}</div>
          {onRefresh && (
            <Button size="xs" variant="outline" disabled={loading} onClick={() => void onRefresh()}>
              <RefreshCw className={cn("h-3 w-3", loading && "animate-spin")} />
              {t("common.refresh")}
            </Button>
          )}
        </div>
      )}
      {errorText && <InlineNotice tone="error">{errorText}</InlineNotice>}
      {notice && <InlineNotice tone="success">{notice}</InlineNotice>}
      {children}
    </div>
  );

  if (embedded) return content;
  if (presentation === "page")
    return open ? (
      <section
        ref={pageRef}
        tabIndex={-1}
        aria-label={title}
        data-testid="entity-view"
        className="flex h-full min-h-0 flex-col bg-canvas focus:outline-none"
      >
        <header className="flex shrink-0 items-center gap-3 border-b border-hairline px-5 py-5 sm:px-8">
          <Button
            variant="ghost"
            size="icon"
            onClick={onClose}
            data-testid="entity-back"
            aria-label={t("nav.backToChat")}
          >
            <ArrowLeft className="h-4 w-4" />
          </Button>
          <div>
            <h1 className="font-display text-xl font-semibold text-ink-primary">{title}</h1>
            {subtitle && <p className="mt-1 text-sm text-ink-muted">{subtitle}</p>}
          </div>
        </header>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-5xl px-5 py-6 sm:px-8">
            {loading && (
              <p role="status" className="mb-3 text-sm text-ink-muted">
                {t("common.loading")}
              </p>
            )}
            {content}
          </div>
        </div>
      </section>
    ) : null;

  return (
    <Drawer open={open} onClose={onClose} title={title} subtitle={subtitle} widthClass={widthClass}>
      {onRefresh && !toolbar && (
        <div className="mb-3 flex justify-end">
          <Button size="xs" variant="outline" disabled={loading} onClick={() => void onRefresh()}>
            <RefreshCw className={cn("h-3 w-3", loading && "animate-spin")} />
            {t("common.refresh")}
          </Button>
        </div>
      )}
      {content}
    </Drawer>
  );
}

export interface FilterChipOption<T extends string> {
  value: T;
  label: string;
}

export function FilterSearchBar<T extends string = string>({
  query,
  onQueryChange,
  placeholder,
  chips,
  activeChip,
  onChipChange,
  trailing,
}: {
  query?: string;
  onQueryChange?: (next: string) => void;
  placeholder?: string;
  chips?: ReadonlyArray<FilterChipOption<T>>;
  activeChip?: T;
  onChipChange?: (next: T) => void;
  trailing?: React.ReactNode;
}) {
  const { t } = useI18n();
  return (
    <div className="space-y-2">
      {(onQueryChange || trailing) && (
        <div className="flex items-center gap-2">
          {onQueryChange && (
            <div className="relative flex-1 min-w-0">
              <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
              <input
                type="text"
                value={query ?? ""}
                onChange={(e) => onQueryChange(e.target.value)}
                placeholder={placeholder}
                className="h-8 w-full rounded-lg border border-hairline bg-canvas pl-8 pr-7 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
              />
              {query && (
                <button
                  type="button"
                  onClick={() => onQueryChange("")}
                  aria-label={t("common.clear")}
                  className="absolute right-2 top-1/2 -translate-y-1/2 text-ink-muted hover:text-ink-primary"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>
          )}
          {trailing}
        </div>
      )}
      {chips && chips.length > 0 && onChipChange && (
        <div className="flex flex-wrap items-center gap-1">
          {chips.map((chip) => {
            const selected = chip.value === activeChip;
            return (
              <button
                key={chip.value}
                type="button"
                onClick={() => onChipChange(chip.value)}
                className={cn(
                  "rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors",
                  selected
                    ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                    : "border-hairline bg-elevated text-ink-secondary hover:text-ink-primary",
                )}
              >
                {chip.label}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function ConfirmDeleteModal({
  open,
  title,
  description,
  confirmLabel,
  busy = false,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  title: string;
  description?: string;
  confirmLabel?: string;
  busy?: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useI18n();
  return (
    <Dialog open={open} onClose={busy ? undefined : onCancel} ariaLabel={title} className="max-w-[420px] p-4">
      <div className="space-y-3">
        <h3 className="text-sm font-semibold text-ink-primary">{title}</h3>
        {description && <p className="text-xs text-ink-secondary leading-relaxed">{description}</p>}
        <div className="flex items-center justify-end gap-2 pt-1">
          <Button size="sm" variant="ghost" disabled={busy} onClick={onCancel}>
            {t("common.cancel")}
          </Button>
          <Button size="sm" variant="danger" disabled={busy} onClick={onConfirm}>
            {confirmLabel ?? t("common.delete")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

export function TagListInput({
  tags,
  onChange,
  placeholder,
  normalize,
}: {
  tags: string[];
  onChange: (next: string[]) => void;
  placeholder?: string;
  normalize?: (raw: string) => string | null;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState("");

  const commitTag = () => {
    const clean = normalize ? normalize(draft) : draft.trim().toLowerCase() || null;
    if (!clean) return;
    if (!tags.includes(clean)) onChange([...tags, clean]);
    setDraft("");
  };

  return (
    <div className="space-y-1.5">
      <div className="flex items-center gap-1.5">
        <input
          type="text"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !isImeComposing(e)) {
              e.preventDefault();
              commitTag();
            }
          }}
          placeholder={placeholder ?? t("common.addTagPlaceholder")}
          className="h-7 flex-1 rounded-lg border border-hairline bg-canvas px-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
        />
        <Button type="button" size="xs" variant="outline" onClick={commitTag} disabled={!draft.trim()}>
          <Plus className="h-3 w-3" />
          {t("common.add")}
        </Button>
      </div>
      {tags.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {tags.map((tag) => (
            <span
              key={tag}
              className="inline-flex items-center gap-1 rounded-full border border-hairline bg-elevated px-2 py-0.5 text-[11px] text-ink-secondary"
            >
              <Tag className="h-2.5 w-2.5" />
              {tag}
              <button
                type="button"
                onClick={() => onChange(tags.filter((item) => item !== tag))}
                className="text-ink-muted hover:text-ink-primary"
                aria-label={t("common.removeNamed", { name: tag })}
              >
                <X className="h-2.5 w-2.5" />
              </button>
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
