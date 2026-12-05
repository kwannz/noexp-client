/**
 * 职责：在当前标签页保留未提交的非凭据设置，并将编辑字段合回最新配置。
 * 边界与依赖：仅使用 sessionStorage 和共享日志；密钥与账户状态永不写入浏览器存储。
 * 核心不变量：存储内容先验证，保存或明确放弃后清除，读取失败向界面报告。
 */
import type { CompactionSettings, GlobalConfig } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { writeTabValue } from "@/core/tabStorage";

const key = "noexp-settings-draft-v1";
type Preferences = Pick<GlobalConfig,
  "gatewayTransport" | "globalUserRules" | "defaultModel" | "maxSelfHealRetries" |
  "defaultPermissionMode" | "commandAllowPrefixes" | "commandDenyPrefixes" |
  "strictGrounding" | "defaultReasoningEffort" | "commitStyle" | "compaction">;
const fields = [
  "gatewayTransport", "globalUserRules", "defaultModel", "maxSelfHealRetries",
  "defaultPermissionMode", "commandAllowPrefixes", "commandDenyPrefixes",
  "strictGrounding", "defaultReasoningEffort", "commitStyle", "compaction",
] satisfies Array<keyof Preferences>;

export function settingsPreferences(config: Preferences): Preferences {
  return {
    gatewayTransport: config.gatewayTransport, globalUserRules: config.globalUserRules,
    defaultModel: config.defaultModel, maxSelfHealRetries: config.maxSelfHealRetries,
    defaultPermissionMode: config.defaultPermissionMode, commandAllowPrefixes: config.commandAllowPrefixes,
    commandDenyPrefixes: config.commandDenyPrefixes, strictGrounding: config.strictGrounding,
    defaultReasoningEffort: config.defaultReasoningEffort ?? "default", commitStyle: config.commitStyle || "repo_conventions",
    compaction: config.compaction,
  };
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
function preferences(value: unknown): value is Preferences {
  return record(value) && (value.gatewayTransport === "websocket" || value.gatewayTransport === "http") &&
    typeof value.globalUserRules === "string" && typeof value.defaultModel === "string" &&
    typeof value.maxSelfHealRetries === "number" && Number.isFinite(value.maxSelfHealRetries) &&
    (value.defaultPermissionMode === "plan" || value.defaultPermissionMode === "collaborate" || value.defaultPermissionMode === "yolo") &&
    strings(value.commandAllowPrefixes) && strings(value.commandDenyPrefixes) && typeof value.strictGrounding === "boolean" &&
    (value.defaultReasoningEffort === "default" || value.defaultReasoningEffort === "low" || value.defaultReasoningEffort === "medium" ||
      value.defaultReasoningEffort === "high" || value.defaultReasoningEffort === "xhigh" || value.defaultReasoningEffort === "max") &&
    typeof value.commitStyle === "string" && compaction(value.compaction);
}

export function restoreSettingsDraft(config: GlobalConfig): { draft: GlobalConfig; failed: boolean } {
  try {
    const raw = sessionStorage.getItem(key);
    if (raw === null) return { draft: { ...config }, failed: false };
    const saved: unknown = JSON.parse(raw);
    if (!record(saved) || typeof saved.origin !== "string" || !preferences(saved.base) || !preferences(saved.draft)) {
      throw new Error("Invalid saved settings draft");
    }
    if (saved.origin !== config.gatewayBaseUrl) return { draft: { ...config }, failed: false };
    const base = saved.base, edited = saved.draft, merged = settingsPreferences(config);
    const apply = <Key extends keyof Preferences>(field: Key) => {
      if (JSON.stringify(base[field]) !== JSON.stringify(edited[field])) merged[field] = edited[field];
    };
    fields.forEach(apply);
    return { draft: { ...config, ...merged }, failed: false };
  } catch (error) {
    logWarn("settings", "draft_memory_unreadable", { error });
    return { draft: { ...config }, failed: true };
  }
}

export function rememberSettingsDraft(config: GlobalConfig, draft: GlobalConfig): boolean {
  const base = settingsPreferences(config), edited = settingsPreferences(draft);
  return writeTabValue(key, JSON.stringify(base) === JSON.stringify(edited) ? null : {
    origin: config.gatewayBaseUrl, base, draft: edited,
  });
}

export function clearSettingsDraft(): boolean {
  return writeTabValue(key, null);
}
