import type { TranslateFn, TranslationKey } from "@/core/i18n";

/**
 * The refusals the NOEXP gateway names (GWA-ERR-01, GWA-ERR-02; the backend maps them in
 * `crates/net/src/gateway_refusal.rs`). Each has its own explanation and next step; those the
 * user fixes under Settings (NOEXP account, API key) offer the Open Settings action.
 */
const copy: Record<string, readonly [TranslationKey, TranslationKey, boolean]> = {
  "NET-050": ["error.gatewayKeyMissing.summary", "error.gatewayKeyMissing.next", true],
  "NET-051": ["error.gatewayKeyInvalid.summary", "error.gatewayKeyInvalid.next", true],
  "NET-052": ["error.gatewayKeyDisabled.summary", "error.gatewayKeyDisabled.next", true],
  "NET-053": ["error.gatewayKeyExpired.summary", "error.gatewayKeyExpired.next", true],
  "NET-054": ["error.gatewayAccountInactive.summary", "error.gatewayAccountInactive.next", false],
  "NET-055": ["error.gatewayBalance.summary", "error.gatewayBalance.next", true],
  "NET-056": ["error.gatewayGroup.summary", "error.gatewayGroup.next", true],
  "NET-057": ["error.gatewayIpDenied.summary", "error.gatewayIpDenied.next", true],
  "NET-058": ["error.gatewayBilling.summary", "error.gatewayBilling.next", true],
  "NET-059": ["error.gatewayKeyQuota.summary", "error.gatewayKeyQuota.next", true],
  "NET-060": ["error.gatewayRateLimit.summary", "error.gatewayRateLimit.next", false],
  "NET-061": ["error.gatewayModel.summary", "error.gatewayModel.next", false],
  "NET-062": ["error.gatewayUsageWindow.summary", "error.gatewayUsageWindow.next", true],
  "NET-063": ["error.gatewaySubscription.summary", "error.gatewaySubscription.next", true],
  "NET-064": ["error.gatewayGroupUnavailable.summary", "error.gatewayGroup.next", true],
  "NET-065": ["error.gatewayAccountMissing.summary", "error.gatewayAccountMissing.next", true],
  "NET-066": ["error.gatewayAuthBlocked.summary", "error.gatewayAuthBlocked.next", true],
};

export function gatewayRefusalDisplay(
  code: string,
  t: TranslateFn,
): { summary: string; nextStep: string; action?: "open_settings" } | null {
  const entry = copy[code];
  if (!entry) return null;
  const [summary, next, settings] = entry;
  return settings
    ? { summary: t(summary), nextStep: t(next), action: "open_settings" }
    : { summary: t(summary), nextStep: t(next) };
}
