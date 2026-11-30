import type { ModelSpec } from "@/core/bindings";

const MODEL_PREFS_KEY = "prism-model-prefs-v1";
const MAX_RECENT_MODELS = 6;

export interface ModelPreferences {
  pinnedIds: string[];
  recentIds: string[];
  customModels: ModelSpec[];
}

export interface RawGatewayModelItem {
  id?: string;
  display_name?: string;
  displayName?: string;
  name?: string;
  owned_by?: string;
  provider?: string;
  context_window?: number;
  context_length?: number;
  max_model_len?: number;
  pricing?: {
    prompt?: string | number;
    completion?: string | number;
  };
}

export const CURATED_MODELS: ModelSpec[] = [
  {
    id: "claude-sonnet-4",
    name: "Claude Sonnet 4",
    provider: "claude",
    tags: ["Reasoning", "Vision", "Tools", "Code"],
    billingMultiplier: 1.0,
    contextWindow: 200000,
    inputPricePer1k: 0.003,
    outputPricePer1k: 0.015,
  },
  {
    id: "gpt-4.1",
    name: "GPT-4.1",
    provider: "openai",
    tags: ["Vision", "Tools", "Fast"],
    billingMultiplier: 1.0,
    contextWindow: 1000000,
    inputPricePer1k: 0.002,
    outputPricePer1k: 0.008,
  },
  {
    id: "o3-mini",
    name: "o3-mini",
    provider: "openai",
    tags: ["Reasoning", "Fast"],
    billingMultiplier: 0.6,
    contextWindow: 200000,
    inputPricePer1k: 0.0011,
    outputPricePer1k: 0.0044,
  },
  {
    id: "deepseek-r1",
    name: "DeepSeek R1",
    provider: "openai",
    tags: ["Reasoning", "Code"],
    billingMultiplier: 0.3,
    contextWindow: 128000,
    inputPricePer1k: 0.00055,
    outputPricePer1k: 0.00219,
  },
  {
    id: "gemini-2.5-pro",
    name: "Gemini 2.5 Pro",
    provider: "openai",
    tags: ["Reasoning", "Vision", "Tools"],
    billingMultiplier: 1.2,
    contextWindow: 1000000,
    inputPricePer1k: 0.00125,
    outputPricePer1k: 0.01,
  },
];

export function extractGatewayHost(baseUrl: string): string {
  try {
    return new URL(baseUrl.trim()).host;
  } catch {
    return baseUrl.trim() || "gateway";
  }
}

function parseNonNegativePrice(raw: string | number | undefined): number | null {
  if (raw === undefined || raw === null) return null;
  if (typeof raw === "string" && raw.trim() === "") return null;
  const num = Number(raw);
  return Number.isFinite(num) && num >= 0 ? num : null;
}

function parsePositiveInt(raw: string | number | undefined): number | undefined {
  if (raw === undefined || raw === null) return undefined;
  if (typeof raw === "string" && raw.trim() === "") return undefined;
  const num = Number(raw);
  return Number.isFinite(num) && num > 0 ? Math.round(num) : undefined;
}

export function synthesizeModelSpec(
  raw: string | RawGatewayModelItem,
  knownModels: ModelSpec[] = CURATED_MODELS,
): ModelSpec {
  const item: RawGatewayModelItem =
    typeof raw === "string" ? { id: raw } : raw;
  const id = (item.id ?? "").trim();
  const explicitCtx =
    item.context_window ?? item.context_length ?? item.max_model_len;
  const parsedCtx = parsePositiveInt(explicitCtx);

  const promptPricing = parseNonNegativePrice(item.pricing?.prompt);
  const completionPricing = parseNonNegativePrice(item.pricing?.completion);
  const hasExplicitPricing =
    promptPricing !== null && completionPricing !== null;

  const normalizePricePer1k = (price: number): number =>
    price === 0 ? 0 : price < 0.001 ? price * 1000 : price;

  const curated = knownModels.find((m) => m.id === id);
  if (curated) {
    const inputPricePer1k = hasExplicitPricing
      ? normalizePricePer1k(promptPricing)
      : curated.inputPricePer1k;
    const outputPricePer1k = hasExplicitPricing
      ? normalizePricePer1k(completionPricing)
      : curated.outputPricePer1k;
    const billingMultiplier = hasExplicitPricing
      ? outputPricePer1k === 0 && inputPricePer1k === 0
        ? 0
        : Math.max(0.1, Number((outputPricePer1k / 0.008).toFixed(1)))
      : curated.billingMultiplier;
    return {
      ...curated,
      name:
        item.display_name?.trim() ||
        item.displayName?.trim() ||
        item.name?.trim() ||
        curated.name,
      contextWindow: parsedCtx ?? curated.contextWindow,
      inputPricePer1k,
      outputPricePer1k,
      billingMultiplier,
    };
  }

  const lower = id.toLowerCase();
  const owned = (item.owned_by ?? item.provider ?? "").toLowerCase();

  let provider = "openai";
  if (lower.includes("claude") || owned.includes("anthropic")) {
    provider = "claude";
  } else if (lower.includes("gemini") || owned.includes("google")) {
    provider = "google";
  } else if (lower.includes("deepseek") || owned.includes("deepseek")) {
    provider = "deepseek";
  } else if (owned && owned !== "system" && owned !== "organization-owner") {
    provider = owned;
  }

  const tags: string[] = [];
  if (
    lower.includes("r1") ||
    lower.startsWith("o1") ||
    lower.startsWith("o3") ||
    lower.startsWith("o4") ||
    lower.includes("think") ||
    lower.includes("reason") ||
    lower.includes("astra") ||
    lower.includes("sol") ||
    lower.includes("gpt-5") ||
    lower.includes("gpt-6") ||
    lower.includes("claude") ||
    lower.includes("gemini-2.5")
  ) {
    tags.push("Reasoning");
  }
  if (
    lower.includes("gpt-4o") ||
    lower.includes("gpt-4.1") ||
    lower.includes("gpt-5") ||
    lower.includes("gpt-6") ||
    lower.includes("claude") ||
    lower.includes("gemini") ||
    lower.includes("vision")
  ) {
    tags.push("Vision");
  }
  if (
    lower.includes("gpt") ||
    lower.includes("claude") ||
    lower.includes("gemini") ||
    lower.includes("qwen")
  ) {
    tags.push("Tools");
  }
  if (
    lower.includes("mini") ||
    lower.includes("nano") ||
    lower.includes("luna") ||
    lower.includes("flash") ||
    lower.includes("haiku") ||
    lower.includes("fast")
  ) {
    tags.push("Fast");
  }
  if (
    lower.includes("coder") ||
    lower.includes("code") ||
    lower.includes("sonnet") ||
    lower.includes("opus") ||
    lower.includes("deepseek") ||
    lower.includes("terra")
  ) {
    tags.push("Code");
  }
  if (tags.length === 0) {
    tags.push("Gateway");
  }

  const contextWindow =
    parsedCtx ??
    (lower.includes("gemini-2.5") || lower.includes("gpt-4.1")
      ? 1000000
      : lower.includes("claude") ||
          lower.includes("gpt-6") ||
          lower.startsWith("o3") ||
          lower.startsWith("o4")
        ? 200000
        : 128000);

  let inputPricePer1k = 0.002;
  let outputPricePer1k = 0.008;
  let billingMultiplier = 1.0;

  if (hasExplicitPricing) {
    // OpenRouter returns price per token; convert to per 1k tokens if tiny
    inputPricePer1k = normalizePricePer1k(promptPricing);
    outputPricePer1k = normalizePricePer1k(completionPricing);
    billingMultiplier =
      inputPricePer1k === 0 && outputPricePer1k === 0
        ? 0
        : Math.max(0.1, Number((outputPricePer1k / 0.008).toFixed(1)));
  } else if (lower === "gpt-6-luna") {
    inputPricePer1k = 0.00006;
    outputPricePer1k = 0.0003;
    billingMultiplier = 0.2;
  } else if (lower === "gpt-6.1-terra") {
    inputPricePer1k = 0.0006;
    outputPricePer1k = 0.003;
    billingMultiplier = 0.5;
  } else if (
    lower === "gpt-6-sol" ||
    lower === "gpt-6.1-sol" ||
    lower === "gpt-6.2-sol"
  ) {
    inputPricePer1k = 0.0012;
    outputPricePer1k = 0.006;
    billingMultiplier = 1.0;
  } else if (lower === "gpt-6.2-astra") {
    inputPricePer1k = 0.0048;
    outputPricePer1k = 0.024;
    billingMultiplier = 2.5;
  } else if (
    lower.includes("mini") ||
    lower.includes("flash") ||
    lower.includes("haiku") ||
    lower.includes("nano")
  ) {
    inputPricePer1k = 0.00015;
    outputPricePer1k = 0.0006;
    billingMultiplier = 0.3;
  }

  const displayName =
    item.display_name?.trim() ||
    item.displayName?.trim() ||
    item.name?.trim() ||
    id;

  return {
    id,
    name: displayName,
    provider,
    tags,
    billingMultiplier,
    contextWindow,
    inputPricePer1k,
    outputPricePer1k,
  };
}

function sanitizeCustomModel(raw: unknown): ModelSpec | null {
  if (!raw || typeof raw !== "object") return null;
  const m = raw as Partial<ModelSpec>;
  if (typeof m.id !== "string" || !m.id.trim()) return null;
  const fallback = synthesizeModelSpec(m.id.trim());
  return {
    id: m.id.trim(),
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
      m.contextWindow > 0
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
    const raw = localStorage.getItem(MODEL_PREFS_KEY);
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
  } catch {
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
  } catch {
    // ignore storage quota errors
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
