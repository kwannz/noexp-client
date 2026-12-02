import type { ModelSpec, ReasoningEffort } from "@/core/bindings";

export const NOEXP_MODEL_ID = "gpt-6.1-terra";
export const NOEXP_GATEWAY_URL = "https://ai.noexp.net/v1";
export const REASONING_EFFORTS: ReadonlyArray<ReasoningEffort> = [
  "default", "low", "medium", "high", "xhigh", "max",
];
export type ModelCatalogStatus = "idle" | "loading" | "synced" | "unconfigured" | "error";

/** The default model from the directory, which may also list other models (GC-01). */
export function defaultCatalogModel(models: ReadonlyArray<ModelSpec>): ModelSpec | null {
  return models.find((model) => model.id === NOEXP_MODEL_ID) ?? null;
}
