/**
 * 职责：渲染系统技能包控制栏（状态提示、版本/协议标签、启停开关与重置）以及单个系统技能详情与 `SKILL.md` 按需预览。
 * 边界与依赖：归属 `src/features/skills/`，仅依赖 `@/core/bindings`、`@/core/errors`、`@/core/i18n`、`@/ui/*` 与 `./skillLogic`，零跨 feature 引用。
 * 核心不变量/约束：零 `as` 断言与零 `transition-all`；`forkSystemSkillDraft` 剥离前置 YAML frontmatter 防双重包裹；已存在用户覆盖时切为编辑覆盖绝不静默覆盖；路由徽章如实反映 `packEnabled && autoRouteMandate && skill.enabled`。
 */
import { Copy, FileText, Layers, Pencil, Play, RotateCcw } from "lucide-react";
import type {
  Skill, SystemSkillContent, SystemSkillKind, SystemSkillPrefOp, SystemSkillsCatalog, SystemSkillSummary,
} from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, InlineNotice, Switch, type BadgeProps } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { createBlankSkillDraft } from "@/features/skills/skillLogic";

export const CHARCOAL_XS = cn(
  "inline-flex items-center justify-center gap-1.5 h-6 px-2.5 rounded-md bg-[#1f1f1f] text-white text-[11px] font-medium hover:bg-[#333333] active:scale-[0.98] duration-fast disabled:pointer-events-none disabled:opacity-45 select-none dark:bg-primary dark:text-primary-ink",
  PRESS_TRANSITION,
);

type BadgeMeta = { labelKey: TranslationKey; variant: NonNullable<BadgeProps["variant"]> };

const KIND_BADGE_META: Record<SystemSkillKind, BadgeMeta> = {
  orchestrator: { labelKey: "skills.systemKind.orchestrator", variant: "warm" },
  task: { labelKey: "skills.systemKind.task", variant: "cool" },
  principle: { labelKey: "skills.systemKind.principle", variant: "neutral" },
};

const AUTO_ROUTE_BADGE_META: Record<SystemSkillKind, BadgeMeta> = {
  orchestrator: { labelKey: "skills.systemRouteOrchestrator", variant: "emerald" },
  task: { labelKey: "skills.systemRouteTask", variant: "emerald" },
  principle: { labelKey: "skills.systemRoutePrinciple", variant: "cool" },
};

function routingBadgeMeta(
  skill: Pick<SystemSkillSummary, "kind" | "enabled">,
  packEnabled: boolean,
  autoRouteMandate: boolean,
): BadgeMeta {
  if (!packEnabled || !skill.enabled) {
    return { labelKey: "skills.systemDisabledBadge", variant: "danger" };
  }
  if (!autoRouteMandate) {
    return { labelKey: "skills.systemRouteManualOnly", variant: "neutral" };
  }
  return AUTO_ROUTE_BADGE_META[skill.kind];
}

const LEADING_YAML_FRONTMATTER_RE = /^---\r?\n(?:[\s\S]*?\r?\n)?---(?:(?:\r?\n)+|$)/;

export function forkSystemSkillDraft(skill: SystemSkillSummary, content: SystemSkillContent): Skill {
  return {
    ...createBlankSkillDraft(),
    id: skill.id,
    title: skill.name,
    subtitle: skill.description,
    category: skill.category,
    systemPrompt: content.markdown.replace(LEADING_YAML_FRONTMATTER_RE, ""),
    tags: [skill.packId, skill.kind].filter((tag) => tag.trim().length > 0),
  };
}

export interface SystemSkillsControlBarProps {
  catalog: SystemSkillsCatalog | null;
  loading: boolean;
  saving: boolean;
  onApplyPrefOp: (op: SystemSkillPrefOp) => void;
}

export function SystemSkillsControlBar({ catalog, loading, saving, onApplyPrefOp }: SystemSkillsControlBarProps) {
  const { t } = useI18n();
  if (!catalog) {
    return (
      <div data-testid="system-skills-controls" className="rounded-xl border border-[#e8e5df] dark:border-hairline bg-surface px-3.5 py-2.5 text-xs text-ink-muted">
        {loading ? t("common.loading") : t("skills.emptySystem")}
      </div>
    );
  }
  const { status, preferences } = catalog;
  const hasCustomPrefs = !preferences.packEnabled || !preferences.autoRouteMandate || preferences.disabledIds.length > 0;
  const versionText = [catalog.packId, catalog.version ? `v${catalog.version}` : "", catalog.license].filter(Boolean).join(" · ");

  return (
    <div data-testid="system-skills-controls" className="rounded-xl border border-[#e8e5df] dark:border-hairline bg-surface px-3.5 py-2.5 space-y-2 text-xs">
      {status.kind === "unavailable" && (
        <InlineNotice tone="error">{t("skills.systemPackUnavailable", { reason: status.reason })}</InlineNotice>
      )}
      {status.kind === "corrupted" && (
        <InlineNotice tone="error">{t("skills.systemPackCorrupted", { code: status.code, reason: status.reason })}</InlineNotice>
      )}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant="neutral" data-testid="system-skills-version-pill">
            <Layers className="h-3 w-3" /><span>{versionText}</span>
          </Badge>
          {hasCustomPrefs && (
            <Button size="xs" variant="ghost" data-testid="system-skills-reset" disabled={saving} onClick={() => onApplyPrefOp({ op: "reset_defaults" })}>
              <RotateCcw className="h-3 w-3" />{t("skills.systemResetDefaults")}
            </Button>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-4">
          <label data-testid="system-pack-enabled-control" className="inline-flex items-center gap-2 text-ink-primary select-none">
            <span>{t("skills.systemPackToggle")}</span>
            <Switch
              checked={preferences.packEnabled}
              disabled={saving || status.kind !== "ready"}
              label={t("skills.systemPackToggle")}
              onCheckedChange={(enabled) => onApplyPrefOp({ op: "set_pack_enabled", enabled })}
            />
          </label>
          <label data-testid="system-auto-route-control" className="inline-flex items-center gap-2 text-ink-primary select-none">
            <span>{t("skills.systemAutoRouteToggle")}</span>
            <Switch
              checked={preferences.autoRouteMandate}
              disabled={saving || status.kind !== "ready" || !preferences.packEnabled}
              label={t("skills.systemAutoRouteToggle")}
              onCheckedChange={(enabled) => onApplyPrefOp({ op: "set_auto_route_mandate", enabled })}
            />
          </label>
        </div>
      </div>
    </div>
  );
}

export interface SystemSkillDetailProps {
  skill: SystemSkillSummary;
  packEnabled: boolean;
  autoRouteMandate: boolean;
  saving: boolean;
  existingUserSkill: Skill | null;
  content: SystemSkillContent | null;
  contentLoading: boolean;
  contentError: unknown;
  onRetryContent: () => void;
  onToggleEnabled: (skillId: string, enabled: boolean) => void;
  onUseInChat?: (slashCommand: string) => void;
  onEditUserOverride: (skill: Skill) => void;
  onForkToCustom: (skill: SystemSkillSummary, content: SystemSkillContent) => void;
}

export function SystemSkillDetail({
  skill, packEnabled, autoRouteMandate, saving, existingUserSkill, content, contentLoading, contentError,
  onRetryContent, onToggleEnabled, onUseInChat, onEditUserOverride, onForkToCustom,
}: SystemSkillDetailProps) {
  const { t } = useI18n();
  const kindMeta = KIND_BADGE_META[skill.kind];
  const routeMeta = routingBadgeMeta(skill, packEnabled, autoRouteMandate);
  const contentErrorText = describeErrorSummary(contentError, t);

  return (
    <div data-testid="system-skill-detail" className="space-y-4 text-xs">
      <div className="flex flex-wrap items-start justify-between gap-3 border-b border-hairline pb-3.5">
        <div className="min-w-0 space-y-1.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <Layers className="h-4 w-4 text-neutral-700 dark:text-ink-secondary shrink-0" />
            <h3 className="text-base font-semibold text-ink-primary">{skill.name}</h3>
            <Badge variant={kindMeta.variant}>{t(kindMeta.labelKey)}</Badge>
            <Badge variant="neutral">{t(`skills.category.${skill.category}`)}</Badge>
            <code data-testid="system-skill-slash-command" className="rounded-md border border-hairline bg-canvas px-1.5 py-0.5 font-mono text-[11px] text-ink-primary">
              {skill.slashCommand}
            </code>
            <Badge variant={routeMeta.variant} data-testid="system-skill-route-badge">
              {t(routeMeta.labelKey)}
            </Badge>
            {skill.referenceCount > 0 && (
              <Badge variant="neutral" data-testid="system-skill-ref-count">
                <FileText className="h-2.5 w-2.5" />
                {t("skills.systemFilesTitle", { count: skill.referenceCount })}
              </Badge>
            )}
          </div>
          {skill.description && <p className="text-ink-secondary leading-relaxed">{skill.description}</p>}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <label data-testid="system-skill-toggle-control" className="inline-flex items-center gap-1.5 text-ink-secondary select-none">
            <span>{t("skills.systemToggleSkill")}</span>
            <Switch
              checked={skill.enabled}
              disabled={saving || !packEnabled}
              label={t("skills.systemToggleSkill")}
              onCheckedChange={(enabled) => onToggleEnabled(skill.id, enabled)}
            />
          </label>
          {onUseInChat && (
            <button type="button" data-testid="system-skill-use-in-chat" className={CHARCOAL_XS}
              disabled={!packEnabled || !skill.enabled} onClick={() => onUseInChat(skill.slashCommand)}>
              <Play className="h-3 w-3" />{t("skills.useInChat")}
            </button>
          )}
          {existingUserSkill ? (
            <Button size="xs" variant="outline" data-testid="system-skill-edit-override" disabled={saving}
              onClick={() => onEditUserOverride(existingUserSkill)}>
              <Pencil className="h-3 w-3" />{t("skills.editMyOverride")}
            </Button>
          ) : (
            <Button size="xs" variant="outline" data-testid="system-skill-fork" disabled={saving || !content}
              onClick={() => { if (content) onForkToCustom(skill, content); }}>
              <Copy className="h-3 w-3" />{t("skills.forkToCustom")}
            </Button>
          )}
        </div>
      </div>

      {!packEnabled && (
        <p className="rounded-xl border border-hairline bg-canvas px-3 py-2 text-xs text-ink-muted">{t("skills.systemPackDisabledHint")}</p>
      )}

      {content && content.relativeFiles.length > 0 && (
        <div className="rounded-xl border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas/70 p-3.5 space-y-2">
          <div className="flex items-center gap-1.5 text-[11px] font-medium text-ink-muted">
            <FileText className="h-3.5 w-3.5" />
            <span>{t("skills.systemFilesTitle", { count: content.relativeFiles.length })}</span>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {content.relativeFiles.map((filePath) => (
              <code key={filePath} className="rounded-md border border-hairline bg-surface px-1.5 py-0.5 font-mono text-[10.5px] text-ink-secondary">
                {filePath}
              </code>
            ))}
          </div>
        </div>
      )}

      <div className="space-y-1.5">
        <div className="text-[11px] font-medium uppercase tracking-wider text-ink-muted">SKILL.md</div>
        {content ? (
          <pre data-testid="system-skill-markdown" className="whitespace-pre-wrap rounded-xl border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas p-3.5 font-mono text-[11.5px] leading-relaxed text-ink-primary">
            {content.markdown}
          </pre>
        ) : contentLoading ? (
          <p role="status" className="rounded-xl border border-hairline bg-canvas p-3.5 text-xs text-ink-muted">{t("skills.systemContentLoading")}</p>
        ) : contentErrorText ? (
          <InlineNotice tone="error" action={<Button size="xs" variant="outline" onClick={onRetryContent}>{t("common.retry")}</Button>}>
            {contentErrorText}
          </InlineNotice>
        ) : null}
      </div>
    </div>
  );
}
