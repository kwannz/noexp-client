import type { ModelSpec, ReasoningEffort } from "@/core/bindings";

export const REASONING_EFFORTS: ReadonlyArray<ReasoningEffort> = [
  "default", "low", "medium", "high", "xhigh", "max",
];

export function availableReasoningEfforts(model?: ModelSpec): ReadonlyArray<ReasoningEffort> {
  return REASONING_EFFORTS.filter((effort) => effort === "default" || model?.supportedEfforts.includes(effort));
}
export type ModelCatalogStatus = "idle" | "loading" | "synced" | "unconfigured" | "error";
