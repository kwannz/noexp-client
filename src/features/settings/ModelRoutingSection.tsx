import type { GlobalConfig } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { REASONING_EFFORTS } from "@/core/models";
import { SegmentedControl } from "@/ui/primitives";

type ModelSettings = Pick<GlobalConfig, "gatewayTransport" | "defaultReasoningEffort">;

export function ModelRoutingSection({ draft, onChange }: {
  draft: ModelSettings;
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
          options={REASONING_EFFORTS.map((value) => ({ value, label: t(`effort.${value}`) }))} />
      </div>
    </section>
  );
}
