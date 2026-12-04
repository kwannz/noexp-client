/**
 * 职责：将真实网关与账户拒绝错误码确定性映射为对话内恢复动作（`GTM-01` / `GTM-03`）。
 * 边界与依赖：归属 `src/core/account/` 纯函数模块，仅依赖 `@/core/i18n` 的 `TranslationKey` 类型，零副作用。
 * 核心不变量/约束：仅映射 `gateway_refusal.rs` 与账户模块真实发出的 8 个错误码，未知错误码一律返回 `null`。
 */
import type { TranslationKey } from "@/core/i18n";

export interface RecoveryAction {
  kind: "top_up" | "sign_in" | "open_settings";
  labelKey: TranslationKey;
}

export function recoveryActionForErrorCode(code: string | null | undefined): RecoveryAction | null {
  const normalized = typeof code === "string" ? code.trim().toUpperCase() : "";
  switch (normalized) {
    case "NET-055":
    case "NET-058":
    case "NET-059":
      return { kind: "top_up", labelKey: "account.purchase" };
    case "ACC-006":
    case "NET-050":
    case "NET-053":
      return { kind: "sign_in", labelKey: "account.signInHero" };
    case "NET-051":
    case "NET-052":
      return { kind: "open_settings", labelKey: "toast.openSettings" };
    default:
      return null;
  }
}
