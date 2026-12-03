import type { TranslateFn, TranslationKey } from "@/core/i18n";

const copy: Record<string, readonly [TranslationKey, TranslationKey]> = {
  "ACC-011": ["account.error.ACC-011.summary", "account.errorNext.checkSignIn"],
  "ACC-010": ["account.error.ACC-010.summary", "account.errorNext.signOut"],
  "ACC-116": ["account.error.ACC-116.summary", "account.error.ACC-116.next"],
  "ACC-039": ["account.error.ACC-039.summary", "account.errorNext.revoke"],
  "ACC-009": ["account.error.ACC-009.summary", "account.errorNext.retry"],
  "ACC-001": ["account.error.ACC-001.summary", "account.errorNext.login"],
  "ACC-002": ["account.error.ACC-002.summary", "account.errorNext.limit"],
  "ACC-003": ["account.error.ACC-003.summary", "account.errorNext.login"],
  "ACC-004": ["account.error.ACC-004.summary", "account.errorNext.config"],
  "ACC-005": ["account.error.ACC-005.summary", "account.errorNext.retry"],
  "ACC-006": ["account.error.ACC-006.summary", "account.errorNext.login"],
  "ACC-007": ["account.error.ACC-007.summary", "account.errorNext.login"],
  "ACC-008": ["account.error.ACC-008.summary", "account.errorNext.retry"],
  "ACC-020": ["account.error.ACC-020.summary", "account.errorNext.admin"],
  "ACC-021": ["account.error.ACC-021.summary", "account.errorNext.admin"],
  "ACC-022": ["account.error.ACC-022.summary", "account.errorNext.retry"],
  "ACC-023": ["account.error.ACC-023.summary", "account.errorNext.admin"],
  "ACC-024": ["account.error.ACC-024.summary", "account.errorNext.keys"],
  "ACC-025": ["account.error.ACC-025.summary", "account.errorNext.device"],
  "ACC-026": ["account.error.ACC-026.summary", "account.errorNext.retry"],
  "ACC-027": ["account.error.ACC-027.summary", "account.errorNext.retry"],
  "ACC-028": ["account.error.ACC-028.summary", "account.errorNext.retry"],
  "ACC-030": ["account.error.ACC-030.summary", "account.errorNext.config"],
  "ACC-031": ["account.error.ACC-031.summary", "account.errorNext.device"],
  "ACC-032": ["account.error.ACC-032.summary", "account.errorNext.admin"],
  "ACC-033": ["account.error.ACC-033.summary", "account.errorNext.keys"],
  "ACC-034": ["account.error.ACC-034.summary", "account.errorNext.retry"],
  "ACC-035": ["account.error.ACC-035.summary", "account.errorNext.retry"],
  "ACC-037": ["account.error.ACC-037.summary", "account.errorNext.storage"],
  "ACC-040": ["account.error.ACC-040.summary", "account.errorNext.lan"],
  "ACC-117": ["account.error.ACC-117.summary", "account.errorNext.config"],
};

export function accountErrorDisplay(code: string, t: TranslateFn): { summary: string; nextStep: string } | null {
  const keys = copy[code];
  return keys ? { summary: t(keys[0]), nextStep: t(keys[1]) } : null;
}
