import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { availableReasoningEfforts } from "@/core/models";
import { ReasoningMetadataNotice } from "@/ui/ReasoningMetadataNotice";
import { SegmentedControl } from "@/ui/primitives";

type ModelSettings = Pick<GlobalConfig, "gatewayTransport" | "defaultReasoningEffort">;

export function ModelRoutingSection({ draft, model, onChange }: {
  draft: ModelSettings;
  model?: ModelSpec;
  onChange: (patch: Partial<ModelSettings>) => void;
}) {
  const { t } = useI18n();
  return (
    <section className="space-y-4" data-testid="model-routing-section">
      <div className="space-y-1.5">
        <h3 className="text-[12px] font-medium text-ink-primary">{t("settings.gatewayTransport")}</h3>
        <SegmentedControl size="xs" value={draft.gatewayTransport} onChange={(gatewayTransport) => onChange({ gatewayTransport })}
          options={[{ value: "websocket", label: t("settings.transportWebsocket") }, { value: "http", label: "HTTP" }]} />
      </div>
      <div className="space-y-1.5">
        <h3 className="text-[12px] font-medium text-ink-primary">{t("settings.defaultEffortLabel")}</h3>
        <SegmentedControl size="xs" value={draft.defaultReasoningEffort ?? "default"}
          onChange={(defaultReasoningEffort) => onChange({ defaultReasoningEffort })}
          options={availableReasoningEfforts(model).map((value) => ({ value, label: t(`effort.${value}`) }))} />
        <ReasoningMetadataNotice model={model} effort={draft.defaultReasoningEffort ?? "default"} />
      </div>
    </section>
  );
}
