/**
 * 职责：在当前标签页保留未提交的非凭据设置，并将编辑字段合回最新配置。
 * 边界与依赖：仅使用 sessionStorage 和共享日志；主网关及所有供应商的密钥与账户状态永不写入浏览器存储。
 * 核心不变量：存储内容先验证，保存或明确放弃后清除，读取失败向界面报告；`apiKey`/`hasApiKey`/`apiKeyHint` 永不落盘。
 */
import type { CompactionSettings, GlobalConfig } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { writeTabValue } from "@/core/tabStorage";

const key = "noexp-settings-draft-v1";

export interface ProviderDraftInput {
  id: string;
  name: string;
  apiKind: string;
  baseUrl: string;
  enabled: boolean;
  apiKey?: string;
  hasApiKey?: boolean;
  apiKeyHint?: string | null;
}

export interface SanitizedProviderDraft {
  id: string;
  name: string;
  apiKind: string;
  baseUrl: string;
  enabled: boolean;
}

export function sanitizeProvidersForDraft(
  providers: readonly ProviderDraftInput[] | undefined,
): SanitizedProviderDraft[] {
  if (!providers) return [];
  return providers.map((p) => ({
    id: p.id,
    name: p.name,
    apiKind: p.apiKind,
    baseUrl: p.baseUrl,
    enabled: p.enabled,
  }));
}

type Preferences = Pick<GlobalConfig,
  "gatewayTransport" | "globalUserRules" | "defaultModel" | "maxSelfHealRetries" |
  "defaultPermissionMode" | "commandAllowPrefixes" | "commandDenyPrefixes" |
  "strictGrounding" | "defaultReasoningEffort" | "commitStyle" | "compaction"> & {
    providers?: SanitizedProviderDraft[];
  };
type ConfigWithOptionalProviders = GlobalConfig & { providers?: readonly ProviderDraftInput[] };

const fields = [
  "gatewayTransport", "globalUserRules", "defaultModel", "maxSelfHealRetries",
  "defaultPermissionMode", "commandAllowPrefixes", "commandDenyPrefixes",
  "strictGrounding", "defaultReasoningEffort", "commitStyle", "compaction",
] satisfies Array<Exclude<keyof Preferences, "providers">>;

export function settingsPreferences(config: Omit<Preferences, "providers"> & { providers?: readonly ProviderDraftInput[] }): Preferences {
  const result: Preferences = {
    gatewayTransport: config.gatewayTransport, globalUserRules: config.globalUserRules,
    defaultModel: config.defaultModel, maxSelfHealRetries: config.maxSelfHealRetries,
    defaultPermissionMode: config.defaultPermissionMode, commandAllowPrefixes: config.commandAllowPrefixes,
    commandDenyPrefixes: config.commandDenyPrefixes, strictGrounding: config.strictGrounding,
    defaultReasoningEffort: config.defaultReasoningEffort ?? "default", commitStyle: config.commitStyle || "repo_conventions",
    compaction: config.compaction,
  };
  if (config.providers !== undefined) {
    result.providers = sanitizeProvidersForDraft(config.providers);
  }
  return result;
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
function reserve(value: unknown): value is CompactionSettings["reserve"] {
  return record(value) && (value.kind === "default" ||
    ((value.kind === "tokens" || value.kind === "percent") && typeof value.value === "number" && Number.isFinite(value.value)));
}
function compaction(value: unknown): value is CompactionSettings {
  return record(value) && typeof value.enabled === "boolean" && reserve(value.reserve) &&
    typeof value.keepRecentTokens === "number" && Number.isFinite(value.keepRecentTokens) &&
    Array.isArray(value.modelOverrides) && value.modelOverrides.every((entry: unknown) =>
      record(entry) && typeof entry.modelId === "string" && reserve(entry.reserve));
}
const strings = (value: unknown): value is string[] => Array.isArray(value) && value.every((item: unknown) => typeof item === "string");
function isSanitizedProviderList(value: unknown): value is SanitizedProviderDraft[] {
  return Array.isArray(value) && value.every((entry: unknown) =>
    record(entry) &&
    typeof entry.id === "string" &&
    typeof entry.name === "string" &&
    typeof entry.apiKind === "string" &&
    typeof entry.baseUrl === "string" &&
    typeof entry.enabled === "boolean" &&
    !("apiKey" in entry) &&
    !("hasApiKey" in entry) &&
    !("apiKeyHint" in entry));
}
function preferences(value: unknown): value is Preferences {
  return record(value) && (value.gatewayTransport === "websocket" || value.gatewayTransport === "http") &&
    typeof value.globalUserRules === "string" && typeof value.defaultModel === "string" &&
    typeof value.maxSelfHealRetries === "number" && Number.isFinite(value.maxSelfHealRetries) &&
    (value.defaultPermissionMode === "plan" || value.defaultPermissionMode === "collaborate" || value.defaultPermissionMode === "yolo") &&
    strings(value.commandAllowPrefixes) && strings(value.commandDenyPrefixes) && typeof value.strictGrounding === "boolean" &&
    (value.defaultReasoningEffort === "default" || value.defaultReasoningEffort === "low" || value.defaultReasoningEffort === "medium" ||
      value.defaultReasoningEffort === "high" || value.defaultReasoningEffort === "xhigh" || value.defaultReasoningEffort === "max") &&
    typeof value.commitStyle === "string" && compaction(value.compaction) &&
    (value.providers === undefined || isSanitizedProviderList(value.providers));
}

function mergeProvidersDraft<T extends ConfigWithOptionalProviders>(
  config: T,
  baseProviders: SanitizedProviderDraft[] | undefined,
  editedProviders: SanitizedProviderDraft[] | undefined,
): ProviderDraftInput[] | undefined {
  if (!config.providers) return undefined;
  if (!baseProviders || !editedProviders) return [...config.providers];
  if (JSON.stringify(baseProviders) === JSON.stringify(editedProviders)) return [...config.providers];
  const existingById = new Map(config.providers.map((p) => [p.id, p]));
  return editedProviders.map((edited) => {
    const existing = existingById.get(edited.id);
    if (existing) {
      return {
        ...existing,
        name: edited.name,
        apiKind: edited.apiKind,
        baseUrl: edited.baseUrl,
        enabled: edited.enabled,
      };
    }
    return {
      ...edited,
      apiKey: "",
      hasApiKey: false,
      apiKeyHint: null,
    };
  });
}

export function restoreSettingsDraft<T extends ConfigWithOptionalProviders>(config: T): { draft: T; failed: boolean } {
  try {
    const raw = sessionStorage.getItem(key);
    if (raw === null) return { draft: { ...config }, failed: false };
    const saved: unknown = JSON.parse(raw);
    if (!record(saved) || typeof saved.origin !== "string" || !preferences(saved.base) || !preferences(saved.draft)) {
      throw new Error("Invalid saved settings draft");
    }
    if (saved.origin !== config.gatewayBaseUrl) return { draft: { ...config }, failed: false };
    const base = saved.base, edited = saved.draft, merged = settingsPreferences(config);
    const apply = <Key extends Exclude<keyof Preferences, "providers">>(field: Key) => {
      if (JSON.stringify(base[field]) !== JSON.stringify(edited[field])) merged[field] = edited[field];
    };
    fields.forEach(apply);
    const mergedProviders = mergeProvidersDraft(config, base.providers, edited.providers);
    return {
      draft: mergedProviders !== undefined
        ? { ...config, ...merged, providers: mergedProviders }
        : { ...config, ...merged },
      failed: false,
    };
  } catch (error) {
    logWarn("settings", "draft_memory_unreadable", { error });
    return { draft: { ...config }, failed: true };
  }
}

export function rememberSettingsDraft<T extends ConfigWithOptionalProviders>(config: T, draft: T): boolean {
  const base = settingsPreferences(config), edited = settingsPreferences(draft);
  return writeTabValue(key, JSON.stringify(base) === JSON.stringify(edited) ? null : {
    origin: config.gatewayBaseUrl, base, draft: edited,
  });
}

export function clearSettingsDraft(): boolean {
  return writeTabValue(key, null);
}
