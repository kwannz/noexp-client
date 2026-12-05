/**
 * 职责：只读展示已保存的压缩偏好，并说明当前版本自动压缩不可用。
 * 边界与依赖：归属 `features/settings`；仅依赖公共绑定与三语词典。
 * 核心不变量：PURGE-LEGACY-ENGINE-01-C 保留真实偏好，删除已下线编辑路径与运行承诺。
 */
import type { CompactionReserve, CompactionSettings } from "@/core/bindings";
import { useI18n } from "@/core/i18n";

const INPUT_CLASS = "w-24 text-right font-mono tabular-nums h-8 px-2 rounded-lg bg-canvas border border-hairline text-[12.5px] text-ink-primary";

function SavedReserve({ reserve, label }: { reserve: CompactionReserve; label: string }) {
  const { t } = useI18n();
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="text-[11px] text-ink-muted">{t(`settings.compactionReserve.${reserve.kind}`)}</span>
      {reserve.kind !== "default" && (
        <input type="number" aria-label={label} value={reserve.value} readOnly className={INPUT_CLASS} />
      )}
    </div>
  );
}

export function CompactionSection({ settings }: { settings: CompactionSettings }) {
  const { t } = useI18n();
  return (
    <fieldset disabled className="min-w-0 rounded-xl bg-elevated/50 border border-hairline p-3.5 space-y-3" data-testid="compaction-section">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h3 className="text-[12.5px] font-medium text-ink-primary">{t("settings.compactionTitle")}</h3>
          <p role="status" className="text-[11px] text-ink-muted">{t("settings.compactionUnavailable")}</p>
        </div>
        <input type="checkbox" checked={settings.enabled} readOnly aria-label={t("settings.compactionEnabled")} />
      </div>
      <div className="space-y-1.5">
        <div className="text-[12px] text-ink-primary">{t("settings.compactionReserveLabel")}</div>
        <SavedReserve reserve={settings.reserve} label={t("settings.compactionReserveLabel")} />
      </div>
      <div className="flex items-center justify-between gap-3">
        <div className="text-[12px] text-ink-primary">{t("settings.compactionKeepRecent")}</div>
        <input type="number" aria-label={t("settings.compactionKeepRecent")} value={settings.keepRecentTokens}
          readOnly className={INPUT_CLASS} />
      </div>
      <div className="space-y-2">
        <div className="text-[12px] text-ink-primary">{t("settings.compactionOverrides")}</div>
        {settings.modelOverrides.length === 0 && <p className="text-[11px] text-ink-muted">{t("common.none")}</p>}
        {settings.modelOverrides.map((entry) => (
          <div key={entry.modelId} className="flex flex-wrap items-center gap-2" data-testid="compaction-override">
            <span className="font-mono text-[11.5px] text-ink-primary">{entry.modelId}</span>
            <SavedReserve reserve={entry.reserve} label={t("settings.compactionOverrideReserve", { model: entry.modelId })} />
          </div>
        ))}
      </div>
    </fieldset>
  );
}
