/**
 * 职责：展示网关声明的默认推理强度与本客户端不能执行的档位。
 * 边界与依赖：只读公共 ModelSpec 和三语文案，供聊天与设置复用。
 * 核心不变量：不把未知工作流映射成普通推理档位，不隐藏失效的用户选择。
 */
import type { ModelSpec, ReasoningEffort } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { availableReasoningEfforts } from "@/core/models";

export function ReasoningMetadataNotice({ model, effort }: { model?: ModelSpec; effort: ReasoningEffort }) {
  const { t } = useI18n();
  return <div className="text-[11px] text-ink-muted space-y-1" data-testid="reasoning-metadata">
    {model?.defaultEffort && <p>{t("effort.modelDefault", { effort: t(`effort.${model.defaultEffort}`) })}</p>}
    {!!model?.unsupportedEfforts?.length && <p>{t("effort.unavailableModes", { modes: model.unsupportedEfforts.join(", ") })}</p>}
    {!availableReasoningEfforts(model).includes(effort) && <p role="status">{t("effort.selectionUnavailable")}</p>}
  </div>;
}
