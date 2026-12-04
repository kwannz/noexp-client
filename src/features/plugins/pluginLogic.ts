/**
 * 职责：MCP 插件清单草稿校验、JSON 导入解析、两阶段审批动作推导与工具名规范化纯逻辑。
 * 边界与依赖：仅依赖 `@/core/bindings` 与 `@/core/log`，零 React/UI 依赖。
 * 核心不变量/约束：插件 ID 严格匹配 `^[a-z0-9][a-z0-9_-]{0,63}$`；JSON 解析使用显式类型守卫，零 `as` 断言。
 */
import type { PluginManifest, PluginRecord, PluginStatus } from "@/core/bindings";
import { logWarn } from "@/core/log";

export interface PluginManifestDraft {
  id: string;
  name: string;
  version: string;
  description: string;
  command: string;
  argsText: string;
  entryPath: string;
  envAllowlistText: string;
}

export function createEmptyManifestDraft(): PluginManifestDraft {
  return {
    id: "",
    name: "",
    version: "0.1.0",
    description: "",
    command: "node",
    argsText: "",
    entryPath: "",
    envAllowlistText: "",
  };
}

const VALID_PLUGIN_ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;

export type ManifestValidationResult =
  | { ok: true; manifest: PluginManifest }
  | { ok: false; code: "missing_fields" | "invalid_id" };

export function validateAndBuildManifest(draft: PluginManifestDraft): ManifestValidationResult {
  const id = draft.id.trim();
  const name = draft.name.trim();
  const command = draft.command.trim();
  const entryPath = draft.entryPath.trim();
  if (!id || !name || !command || !entryPath) return { ok: false, code: "missing_fields" };
  if (!VALID_PLUGIN_ID_RE.test(id)) return { ok: false, code: "invalid_id" };

  return {
    ok: true,
    manifest: {
      id,
      name,
      version: draft.version.trim() || "0.1.0",
      description: draft.description.trim(),
      command,
      args: draft.argsText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean),
      entryPath,
      envAllowlist: [...new Set(draft.envAllowlistText.split(/[\r\n,]+/).map((p) => p.trim()).filter(Boolean))],
      manifestHash: "",
      entryHash: "",
    },
  };
}

function isRecord(val: unknown): val is Record<string, unknown> {
  return typeof val === "object" && val !== null && !Array.isArray(val);
}

export function parseManifestJsonToDraft(
  rawJson: string,
): { ok: true; draft: PluginManifestDraft } | { ok: false } {
  try {
    const parsed: unknown = JSON.parse(rawJson);
    if (!isRecord(parsed)) return { ok: false };
    const str = (v: unknown, fallback = "") => (typeof v === "string" ? v : fallback);
    const strArr = (v: unknown) =>
      Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
    return {
      ok: true,
      draft: {
        id: str(parsed.id),
        name: str(parsed.name),
        version: str(parsed.version, "0.1.0"),
        description: str(parsed.description),
        command: str(parsed.command, "node"),
        argsText: strArr(parsed.args).join("\n"),
        entryPath: str(parsed.entryPath),
        envAllowlistText: strArr(parsed.envAllowlist).join(", "),
      },
    };
  } catch (err) {
    logWarn("plugins", "parse_manifest_json_draft_failed", err);
    return { ok: false };
  }
}

export type PluginPrimaryStep = "approve_start" | "enable_tools" | "disable";

export function resolvePluginPrimaryStep(status: PluginStatus): PluginPrimaryStep {
  if (status === "tools_pending") return "enable_tools";
  if (status === "enabled") return "disable";
  return "approve_start";
}

function sanitizeSegment(raw: string): string {
  return raw.trim().replace(/[^a-zA-Z0-9_]/g, "_") || "mcp";
}

export function formatQualifiedPluginToolName(pluginId: string, toolName: string): string {
  return `mcp__${sanitizeSegment(pluginId)}__${sanitizeSegment(toolName)}`;
}

export function isPluginTampered(record: PluginRecord): boolean {
  return record.status === "tampered";
}
