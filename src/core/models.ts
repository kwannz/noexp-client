import type { ModelSpec, ReasoningEffort } from "@/core/bindings";

export const REASONING_EFFORTS: ReadonlyArray<ReasoningEffort> = [
  "default", "low", "medium", "high", "xhigh", "max",
];

export function availableReasoningEfforts(model?: ModelSpec): ReadonlyArray<ReasoningEffort> {
  return REASONING_EFFORTS.filter((effort) => effort === "default" || model?.supportedEfforts.includes(effort));
}
export type ModelCatalogStatus = "idle" | "loading" | "synced" | "unconfigured" | "error";

export interface ProviderModelGroup<T extends { providerId?: string } = ModelSpec> {
  providerId: string;
  label: string;
  items: T[];
}

export function formatProviderLabel(providerId: string): string {
  if (providerId === "noexp") return "NOEXP";
  if (providerId === "deepseek") return "DeepSeek";
  return providerId;
}

export function groupModelsByProvider<T extends { providerId?: string }>(
  models: readonly T[],
): ProviderModelGroup<T>[] {
  const byProvider = new Map<string, T[]>();
  for (const model of models) {
    const pid = model.providerId || "noexp";
    const list = byProvider.get(pid);
    if (list) list.push(model);
    else byProvider.set(pid, [model]);
  }
  return Array.from(byProvider.keys())
    .sort((a, b) => {
      if (a === "noexp") return -1;
      if (b === "noexp") return 1;
      if (a === "deepseek") return -1;
      if (b === "deepseek") return 1;
      return a.localeCompare(b);
    })
    .map((pid) => ({
      providerId: pid,
      label: formatProviderLabel(pid),
      items: byProvider.get(pid) ?? [],
    }));
}
