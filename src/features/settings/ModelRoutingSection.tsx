import { Sliders } from "lucide-react";
import type { GlobalConfig, ModelSpec, ReasoningEffort } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export type CommitStyleValue =
  | "repo_conventions"
  | "conventional_commits"
  | "custom";

export interface ModelRoutingSectionProps {
  draft: Pick<
    GlobalConfig,
    | "auxiliaryModel"
    | "commitModel"
    | "defaultReasoningEffort"
    | "commitStyle"
  >;
  models: ModelSpec[];
  onChange: (
    patch: Partial<
      Pick<
        GlobalConfig,
        | "auxiliaryModel"
        | "commitModel"
        | "defaultReasoningEffort"
        | "commitStyle"
      >
    >,
  ) => void;
  className?: string;
}

function normalizeCommitStyle(raw: string | undefined): CommitStyleValue {
  if (raw === "conventional_commits" || raw === "custom") return raw;
  return "repo_conventions";
}

export function ModelRoutingSection({
  draft,
  models,
  onChange,
  className,
}: ModelRoutingSectionProps) {
  const { t } = useI18n();
  const auxValue = draft.auxiliaryModel ?? "";
  const commitValue = draft.commitModel ?? "";
  const hasAuxInList = !auxValue || models.some((m) => m.id === auxValue);
  const hasCommitInList = !commitValue || models.some((m) => m.id === commitValue);
  const effortValue: ReasoningEffort = draft.defaultReasoningEffort ?? "default";
  const commitStyleValue = normalizeCommitStyle(draft.commitStyle);

  return (
    <section
      data-testid="model-routing-settings-section"
      className={cn(
        "rounded-xl border border-hairline bg-elevated/40 p-4 space-y-4",
        className,
      )}
    >
      <div className="space-y-0.5">
        <div className="flex items-center gap-2">
          <Sliders className="h-4 w-4 text-accent-cool" />
          <h3 className="text-[13.5px] font-semibold text-ink-primary">
            {t("settings.routingTitle")}
          </h3>
        </div>
        <p className="text-[11.5px] text-ink-muted leading-relaxed">
          {t("settings.routingSubtitle")}
        </p>
      </div>

      {/* Auxiliary Model */}
      <div className="space-y-1.5">
        <label
          htmlFor="settings-auxiliary-model"
          className="block text-[12px] font-medium text-ink-primary"
        >
          {t("settings.auxiliaryModelLabel")}
        </label>
        <select
          id="settings-auxiliary-model"
          data-testid="settings-auxiliary-model"
          value={auxValue}
          onChange={(e) =>
            onChange({
              auxiliaryModel: e.target.value.trim() ? e.target.value.trim() : null,
            })
          }
          className="w-full h-9 px-3 rounded-lg bg-surface border border-hairline text-[12.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60 transition-colors"
        >
          <option value="" className="bg-surface">
            {t("settings.followActiveModel")}
          </option>
          {!hasAuxInList && (
            <option value={auxValue} className="bg-surface">
              {t("settings.customModelOption", { model: auxValue })}
            </option>
          )}
          {models.map((m) => (
            <option key={m.id} value={m.id} className="bg-surface">
              {m.name} ({m.billingMultiplier.toFixed(1)}x)
            </option>
          ))}
        </select>
        <p className="text-[11px] text-ink-muted">
          {t("settings.auxiliaryModelDesc")}
        </p>
      </div>

      {/* Commit Message Model */}
      <div className="space-y-1.5">
        <label
          htmlFor="settings-commit-model"
          className="block text-[12px] font-medium text-ink-primary"
        >
          {t("settings.commitModelLabel")}
        </label>
        <select
          id="settings-commit-model"
          data-testid="settings-commit-model"
          value={commitValue}
          onChange={(e) =>
            onChange({
              commitModel: e.target.value.trim() ? e.target.value.trim() : null,
            })
          }
          className="w-full h-9 px-3 rounded-lg bg-surface border border-hairline text-[12.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60 transition-colors"
        >
          <option value="" className="bg-surface">
            {t("settings.followAuxOrMainModel")}
          </option>
          {!hasCommitInList && (
            <option value={commitValue} className="bg-surface">
              {t("settings.customModelOption", { model: commitValue })}
            </option>
          )}
          {models.map((m) => (
            <option key={m.id} value={m.id} className="bg-surface">
              {m.name} ({m.billingMultiplier.toFixed(1)}x)
            </option>
          ))}
        </select>
        <p className="text-[11px] text-ink-muted">
          {t("settings.commitModelDesc")}
        </p>
      </div>

      {/* Default Reasoning Effort */}
      <div className="space-y-1.5">
        <div className="text-[12px] font-medium text-ink-primary">
          {t("settings.defaultEffortLabel")}
        </div>
        <SegmentedControl
          size="xs"
          value={effortValue}
          onChange={(next) => onChange({ defaultReasoningEffort: next })}
          options={[
            { value: "default", label: t("effort.default") },
            { value: "low", label: t("effort.low") },
            { value: "medium", label: t("effort.medium") },
            { value: "high", label: t("effort.high") },
            { value: "max", label: t("effort.max") },
          ]}
        />
        <p className="text-[11px] text-ink-muted">
          {t("settings.defaultEffortDesc")}
        </p>
      </div>

      {/* Commit Style */}
      <div className="space-y-1.5">
        <div className="text-[12px] font-medium text-ink-primary">
          {t("settings.commitStyleLabel")}
        </div>
        <SegmentedControl
          size="xs"
          value={commitStyleValue}
          onChange={(next) => onChange({ commitStyle: next })}
          options={[
            {
              value: "repo_conventions",
              label: t("settings.commitStyle.repo_conventions"),
            },
            {
              value: "conventional_commits",
              label: t("settings.commitStyle.conventional_commits"),
            },
            {
              value: "custom",
              label: t("settings.commitStyle.custom"),
            },
          ]}
        />
        <p className="text-[11px] text-ink-muted">
          {t("settings.commitStyleDesc")}
        </p>
      </div>
    </section>
  );
}
