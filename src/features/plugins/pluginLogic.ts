import type {
  PluginManifest,
  PluginRecord,
  PluginStatus,
} from "@/core/bindings";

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

export function parseLineList(raw: string): string[] {
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

export function parseEnvAllowlist(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of raw.split(/[\r\n,]+/)) {
    const trimmed = part.trim();
    if (trimmed && !seen.has(trimmed)) {
      seen.add(trimmed);
      out.push(trimmed);
    }
  }
  return out;
}

const VALID_PLUGIN_ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;

export type ManifestValidationResult =
  | { ok: true; manifest: PluginManifest }
  | { ok: false; code: "missing_fields" | "invalid_id" };

export function validateAndBuildManifest(
  draft: PluginManifestDraft,
): ManifestValidationResult {
  const id = draft.id.trim();
  const name = draft.name.trim();
  const command = draft.command.trim();
  const entryPath = draft.entryPath.trim();

  if (!id || !name || !command || !entryPath) {
    return { ok: false, code: "missing_fields" };
  }
  if (!VALID_PLUGIN_ID_RE.test(id)) {
    return { ok: false, code: "invalid_id" };
  }

  return {
    ok: true,
    manifest: {
      id,
      name,
      version: draft.version.trim() || "0.1.0",
      description: draft.description.trim(),
      command,
      args: parseLineList(draft.argsText),
      entryPath,
      envAllowlist: parseEnvAllowlist(draft.envAllowlistText),
      manifestHash: "",
      entryHash: "",
    },
  };
}

export function parseManifestJsonToDraft(
  rawJson: string,
): { ok: true; draft: PluginManifestDraft } | { ok: false } {
  try {
    const parsed = JSON.parse(rawJson) as Partial<PluginManifest>;
    if (!parsed || typeof parsed !== "object") {
      return { ok: false };
    }
    return {
      ok: true,
      draft: {
        id: typeof parsed.id === "string" ? parsed.id : "",
        name: typeof parsed.name === "string" ? parsed.name : "",
        version: typeof parsed.version === "string" ? parsed.version : "0.1.0",
        description:
          typeof parsed.description === "string" ? parsed.description : "",
        command: typeof parsed.command === "string" ? parsed.command : "node",
        argsText: Array.isArray(parsed.args)
          ? parsed.args.filter((a): a is string => typeof a === "string").join("\n")
          : "",
        entryPath: typeof parsed.entryPath === "string" ? parsed.entryPath : "",
        envAllowlistText: Array.isArray(parsed.envAllowlist)
          ? parsed.envAllowlist
              .filter((e): e is string => typeof e === "string")
              .join(", ")
          : "",
      },
    };
  } catch (err) {
    console.warn("[noexp/plugins] failed to parse manifest JSON draft:", err);
    return { ok: false };
  }
}

export type PluginPrimaryStep = "approve_start" | "enable_tools" | "disable";

/**
 * Resolves the primary two-step lifecycle action for a plugin card (Section 6.9 #1/#2).
 * `manifest_pending`, `tampered`, and `disabled` all require Step 1 manifest review + start;
 * `tools_pending` proceeds to Step 2 tool approval; `enabled` offers Disable.
 */
export function resolvePluginPrimaryStep(
  status: PluginStatus,
): PluginPrimaryStep {
  if (status === "tools_pending") return "enable_tools";
  if (status === "enabled") return "disable";
  return "approve_start";
}

function sanitizePluginToolSegment(raw: string): string {
  const sanitized = raw
    .trim()
    .replace(/[^a-zA-Z0-9-]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return sanitized.length > 0 ? sanitized : "tool";
}

export function formatQualifiedPluginToolName(
  pluginId: string,
  toolName: string,
): string {
  return `plugin__${sanitizePluginToolSegment(pluginId)}__${sanitizePluginToolSegment(toolName)}`;
}

export function countAutoApprovedTools(record: PluginRecord): number {
  return record.tools.filter((tool) => tool.autoApprove).length;
}

export function isPluginTampered(record: PluginRecord): boolean {
  return record.status === "tampered";
}
