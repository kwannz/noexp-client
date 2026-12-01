import type { ModelSpec, ReasoningEffort } from "@/core/bindings";

const VALID_REASONING_EFFORTS: ReadonlyArray<ReasoningEffort> = [
  "default",
  "low",
  "medium",
  "high",
  "max",
];

function sanitizeSupportedEfforts(raw: unknown): ReasoningEffort[] {
  if (!Array.isArray(raw)) return ["default"];
  const seen = new Set<ReasoningEffort>();
  for (const item of raw) {
    if (
      typeof item === "string" &&
      (VALID_REASONING_EFFORTS as readonly string[]).includes(item)
    ) {
      seen.add(item as ReasoningEffort);
    }
  }
  if (seen.size === 0) return ["default"];
  return VALID_REASONING_EFFORTS.filter((e) => seen.has(e));
}

export function getSupportedEfforts(model: ModelSpec | null): ReasoningEffort[] {
  if (!model) return ["default"];
  if (Array.isArray(model.supportedEfforts) && model.supportedEfforts.length > 0) {
    return sanitizeSupportedEfforts(model.supportedEfforts);
  }
  if (model.tags.some((tag) => tag.toLowerCase() === "reasoning")) {
    return ["default", "low", "medium", "high"];
  }
  return ["default"];
}

export function clampReasoningEffort(
  effort: ReasoningEffort,
  supported: ReadonlyArray<ReasoningEffort>,
): ReasoningEffort {
  if (supported.includes(effort)) return effort;
  if (effort === "max" && supported.includes("high")) return "high";
  return supported[0] ?? "default";
}

const MODEL_PREFS_KEY = "noexp-model-prefs-v1";
const LEGACY_MODEL_PREFS_KEY = "prism-model-prefs-v1";
const MAX_RECENT_MODELS = 6;

export type ModelCatalogStatus =
  | "idle"
  | "loading"
  | "synced"
  | "unconfigured"
  | "error";

export interface ModelPreferences {
  pinnedIds: string[];
  recentIds: string[];
  customModels: ModelSpec[];
}

/**
 * Resolves the active model strictly from live gateway models or user-saved custom models.
 * Returns `null` when no models are available instead of fabricating a static fallback spec.
 */
export function resolveActiveModel(
  catalogModels: ReadonlyArray<ModelSpec>,
  selectedModelId: string,
  customModels: ReadonlyArray<ModelSpec>,
): ModelSpec | null {
  const clean = selectedModelId.trim();
  if (clean) {
    const inCatalog = catalogModels.find((m) => m.id === clean);
    if (inCatalog) return inCatalog;
    const inCustom = customModels.find((m) => m.id === clean);
    if (inCustom) return inCustom;
  }
  return catalogModels[0] ?? null;
}

export function extractGatewayHost(baseUrl: string): string {
  try {
    return new URL(baseUrl.trim()).host;
  } catch {
    return baseUrl.trim() || "gateway";
  }
}

export function createCustomModelSpec(
  rawId: string,
  rawName?: string,
  provider: string = "openai",
): ModelSpec {
  const id = rawId.trim();
  const name = rawName?.trim() || id;
  const cleanProvider = provider.trim() || "openai";
  return {
    id,
    name,
    provider: cleanProvider,
    tags: ["Custom"],
    billingMultiplier: 1.0,
    contextWindow: 0,
    inputPricePer1k: 0,
    outputPricePer1k: 0,
    isEstimated: true,
    supportedEfforts: ["default"],
  };
}

function sanitizeCustomModel(raw: unknown): ModelSpec | null {
  if (!raw || typeof raw !== "object") return null;
  const m = raw as Partial<ModelSpec>;
  if (typeof m.id !== "string" || !m.id.trim()) return null;
  const fallback = createCustomModelSpec(m.id.trim());
  return {
    id: fallback.id,
    name:
      typeof m.name === "string" && m.name.trim()
        ? m.name.trim()
        : fallback.name,
    provider:
      typeof m.provider === "string" && m.provider.trim()
        ? m.provider.trim()
        : fallback.provider,
    tags: Array.isArray(m.tags)
      ? m.tags.filter((t): t is string => typeof t === "string" && t.length > 0)
      : fallback.tags,
    billingMultiplier:
      typeof m.billingMultiplier === "number" &&
      Number.isFinite(m.billingMultiplier) &&
      m.billingMultiplier >= 0
        ? m.billingMultiplier
        : fallback.billingMultiplier,
    contextWindow:
      typeof m.contextWindow === "number" &&
      Number.isFinite(m.contextWindow) &&
      m.contextWindow >= 0
        ? Math.round(m.contextWindow)
        : fallback.contextWindow,
    inputPricePer1k:
      typeof m.inputPricePer1k === "number" &&
      Number.isFinite(m.inputPricePer1k) &&
      m.inputPricePer1k >= 0
        ? m.inputPricePer1k
        : fallback.inputPricePer1k,
    outputPricePer1k:
      typeof m.outputPricePer1k === "number" &&
      Number.isFinite(m.outputPricePer1k) &&
      m.outputPricePer1k >= 0
        ? m.outputPricePer1k
        : fallback.outputPricePer1k,
    isEstimated:
      typeof m.isEstimated === "boolean" ? m.isEstimated : fallback.isEstimated,
    supportedEfforts: sanitizeSupportedEfforts(m.supportedEfforts),
  };
}

function dedupeStrings(values: unknown[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const val of values) {
    if (typeof val !== "string") continue;
    const clean = val.trim();
    if (!clean || seen.has(clean)) continue;
    seen.add(clean);
    out.push(clean);
  }
  return out;
}

export function loadModelPreferences(): ModelPreferences {
  if (typeof localStorage === "undefined") {
    return { pinnedIds: [], recentIds: [], customModels: [] };
  }
  try {
    let raw = localStorage.getItem(MODEL_PREFS_KEY);
    if (!raw) {
      const legacy = localStorage.getItem(LEGACY_MODEL_PREFS_KEY);
      if (legacy) {
        localStorage.setItem(MODEL_PREFS_KEY, legacy);
        raw = legacy;
      }
    }
    if (!raw) {
      return { pinnedIds: [], recentIds: [], customModels: [] };
    }
    const parsed = JSON.parse(raw) as Partial<ModelPreferences>;
    const seenCustom = new Set<string>();
    const customModels: ModelSpec[] = [];
    if (Array.isArray(parsed.customModels)) {
      for (const entry of parsed.customModels) {
        const sanitized = sanitizeCustomModel(entry);
        if (sanitized && !seenCustom.has(sanitized.id)) {
          seenCustom.add(sanitized.id);
          customModels.push(sanitized);
        }
      }
    }
    return {
      pinnedIds: Array.isArray(parsed.pinnedIds)
        ? dedupeStrings(parsed.pinnedIds)
        : [],
      recentIds: Array.isArray(parsed.recentIds)
        ? dedupeStrings(parsed.recentIds).slice(0, MAX_RECENT_MODELS)
        : [],
      customModels,
    };
  } catch (err) {
    console.error("[noexp/models] failed to load model preferences:", err);
    return { pinnedIds: [], recentIds: [], customModels: [] };
  }
}

export function saveModelPreferences(prefs: ModelPreferences): void {
  if (typeof localStorage === "undefined") return;
  try {
    const seenCustom = new Set<string>();
    const customModels: ModelSpec[] = [];
    for (const cm of prefs.customModels) {
      const sanitized = sanitizeCustomModel(cm);
      if (sanitized && !seenCustom.has(sanitized.id)) {
        seenCustom.add(sanitized.id);
        customModels.push(sanitized);
      }
    }
    localStorage.setItem(
      MODEL_PREFS_KEY,
      JSON.stringify({
        pinnedIds: dedupeStrings(prefs.pinnedIds),
        recentIds: dedupeStrings(prefs.recentIds).slice(0, MAX_RECENT_MODELS),
        customModels,
      }),
    );
  } catch (err) {
    console.error("[noexp/models] failed to persist model preferences:", err);
  }
}

export function recordRecentModel(
  recentIds: string[],
  modelId: string,
): string[] {
  const clean = modelId.trim();
  if (!clean) return recentIds;
  return [clean, ...recentIds.filter((id) => id !== clean)].slice(
    0,
    MAX_RECENT_MODELS,
  );
}

export function mergeModelCatalog(
  baseModels: ModelSpec[],
  customModels: ModelSpec[],
): ModelSpec[] {
  const seen = new Set<string>();
  const out: ModelSpec[] = [];
  for (const m of baseModels) {
    if (!seen.has(m.id)) {
      seen.add(m.id);
      out.push(m);
    }
  }
  for (const cm of customModels) {
    if (!seen.has(cm.id)) {
      seen.add(cm.id);
      const safeTags = Array.isArray(cm.tags) ? cm.tags : [];
      out.push({
        ...cm,
        tags: safeTags.includes("Custom") ? safeTags : [...safeTags, "Custom"],
      });
    }
  }
  return out;
}

export function sortModelsForPicker(
  models: ModelSpec[],
  pinnedIds: string[],
  recentIds: string[],
): ModelSpec[] {
  const pinnedSet = new Set(pinnedIds);
  const recentRank = new Map<string, number>();
  recentIds.forEach((id, idx) => recentRank.set(id, idx));

  return [...models].sort((a, b) => {
    const ap = pinnedSet.has(a.id) ? 0 : 1;
    const bp = pinnedSet.has(b.id) ? 0 : 1;
    if (ap !== bp) return ap - bp;

    const ar = recentRank.get(a.id);
    const br = recentRank.get(b.id);
    if (ar !== undefined && br !== undefined) return ar - br;
    if (ar !== undefined) return -1;
    if (br !== undefined) return 1;
    return 0;
  });
}
