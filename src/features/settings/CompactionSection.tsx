import { Plus, X } from "lucide-react";
import type {
  CompactionReserve,
  CompactionSettings,
  GlobalConfig,
  ModelSpec,
} from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { Button, SegmentedControl, Switch } from "@/ui/primitives";

type CompactionDraft = Pick<GlobalConfig, "compaction">;
type ReserveKind = CompactionReserve["kind"];

/** The largest reserve percentage the backend accepts (`MAX_COMPACTION_RESERVE_PERCENT`). */
const MAX_RESERVE_PERCENT = 90;

/** Switches a reserve to `kind`, starting from the default share or the default floor. */
function reserveOfKind(kind: ReserveKind): CompactionReserve {
  if (kind === "percent") return { kind, value: 15 };
  if (kind === "tokens") return { kind, value: 16384 };
  return { kind: "default" };
}

function clampReserve(reserve: CompactionReserve, raw: number): CompactionReserve {
  if (reserve.kind === "default") return reserve;
  const value = Math.floor(Number.isFinite(raw) ? raw : 0);
  return reserve.kind === "percent"
    ? { kind: "percent", value: Math.min(MAX_RESERVE_PERCENT, Math.max(0, value)) }
    : { kind: "tokens", value: Math.max(1, value) };
}

const inputClass =
  "w-24 text-right font-mono tabular-nums h-8 px-2 rounded-lg bg-canvas border border-hairline text-[12.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60";

function ReserveEditor({ reserve, onChange, label }: {
  reserve: CompactionReserve;
  onChange: (next: CompactionReserve) => void;
  label: string;
}) {
  const { t } = useI18n();
  return (
    <div className="flex flex-wrap items-center gap-2">
      <SegmentedControl
        size="xs"
        value={reserve.kind}
        onChange={(kind: ReserveKind) => onChange(reserveOfKind(kind))}
        options={(["default", "percent", "tokens"] as const).map((value) => ({
          value,
          label: t(`settings.compactionReserve.${value}`),
        }))}
      />
      {reserve.kind !== "default" && (
        <input
          type="number"
          aria-label={label}
          min={reserve.kind === "percent" ? 0 : 1}
          max={reserve.kind === "percent" ? MAX_RESERVE_PERCENT : undefined}
          value={reserve.value}
          onChange={(e) => onChange(clampReserve(reserve, Number(e.target.value)))}
          className={inputClass}
        />
      )}
    </div>
  );
}

/** CTX-TRIG-01: automatic compaction on/off, the reserve, the verbatim tail and per-model reserves. */
export function CompactionSection({ draft, models, onChange }: {
  draft: CompactionDraft;
  models: ModelSpec[];
  onChange: (patch: CompactionDraft) => void;
}) {
  const { t } = useI18n();
  const settings = draft.compaction;
  const update = (patch: Partial<CompactionSettings>) =>
    onChange({ compaction: { ...settings, ...patch } });
  const unused = models.filter(
    (model) => !settings.modelOverrides.some((entry) => entry.modelId === model.id),
  );
  return (
    <section className="rounded-xl bg-elevated/50 border border-hairline p-3.5 space-y-3" data-testid="compaction-section">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h3 className="text-[12.5px] font-medium text-ink-primary">{t("settings.compactionTitle")}</h3>
          <p className="text-[11px] text-ink-muted">{t("settings.compactionDesc")}</p>
        </div>
        <Switch
          checked={settings.enabled}
          onCheckedChange={(enabled) => update({ enabled })}
          label={t("settings.compactionEnabled")}
        />
      </div>
      {!settings.enabled && (
        <p role="status" className="text-[11px] text-accent-warm">{t("settings.compactionOffHint")}</p>
      )}
      <div className="space-y-1.5">
        <div className="text-[12px] text-ink-primary">{t("settings.compactionReserveLabel")}</div>
        <div className="text-[11px] text-ink-muted">{t("settings.compactionReserveDesc")}</div>
        <ReserveEditor
          reserve={settings.reserve}
          label={t("settings.compactionReserveLabel")}
          onChange={(reserve) => update({ reserve })}
        />
      </div>
      <div className="flex items-center justify-between gap-3">
        <div>
          <div className="text-[12px] text-ink-primary">{t("settings.compactionKeepRecent")}</div>
          <div className="text-[11px] text-ink-muted">{t("settings.compactionKeepRecentDesc")}</div>
        </div>
        <input
          type="number"
          min={0}
          aria-label={t("settings.compactionKeepRecent")}
          value={settings.keepRecentTokens}
          onChange={(e) =>
            update({ keepRecentTokens: Math.max(0, Math.floor(Number(e.target.value) || 0)) })
          }
          className={inputClass}
        />
      </div>
      <div className="space-y-2">
        <div className="text-[12px] text-ink-primary">{t("settings.compactionOverrides")}</div>
        {settings.modelOverrides.map((entry, index) => (
          <div key={entry.modelId} className="flex flex-wrap items-center gap-2" data-testid="compaction-override">
            <span className="font-mono text-[11.5px] text-ink-primary">{entry.modelId}</span>
            <ReserveEditor
              reserve={entry.reserve}
              label={t("settings.compactionOverrideReserve", { model: entry.modelId })}
              onChange={(reserve) =>
                update({
                  modelOverrides: settings.modelOverrides.map((other, at) =>
                    at === index ? { ...other, reserve } : other,
                  ),
                })
              }
            />
            <Button
              variant="ghost"
              size="xs"
              aria-label={t("settings.compactionRemoveOverride", { model: entry.modelId })}
              onClick={() =>
                update({ modelOverrides: settings.modelOverrides.filter((_, at) => at !== index) })
              }
            >
              <X className="h-3 w-3" />
            </Button>
          </div>
        ))}
        {unused.length > 0 ? (
          <div className="flex items-center gap-2">
            <select
              aria-label={t("settings.compactionAddOverride")}
              data-testid="compaction-add-override"
              value=""
              onChange={(e) => {
                if (!e.target.value) return;
                update({
                  modelOverrides: [
                    ...settings.modelOverrides,
                    { modelId: e.target.value, reserve: settings.reserve },
                  ],
                });
              }}
              className="h-8 px-2 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
            >
              <option value="">{t("settings.compactionAddOverride")}</option>
              {unused.map((model) => (
                <option key={model.id} value={model.id}>{model.id}</option>
              ))}
            </select>
            <Plus className="h-3.5 w-3.5 text-ink-muted" aria-hidden />
          </div>
        ) : (
          models.length === 0 && (
            <p className="text-[11px] text-ink-muted">{t("settings.compactionNoModels")}</p>
          )
        )}
      </div>
    </section>
  );
}
