import type { ReasoningEffort } from "@/core/bindings";

export const REASONING_EFFORTS: ReadonlyArray<ReasoningEffort> = [
  "default", "low", "medium", "high", "xhigh", "max",
];
export type ModelCatalogStatus = "idle" | "loading" | "synced" | "unconfigured" | "error";
