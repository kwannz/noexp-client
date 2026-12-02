/**
 * UI-04: the actions a tool needs that only App's hooks can perform (they own the model
 * directory, the theme, and the send and tree-refresh paths). App provides them once; a tool
 * takes what it uses here, and reads its data from the stores. Adding a tool does not touch
 * App unless it needs a new App-owned action.
 */
import { createContext, useContext } from "react";
import type { CompactionSegment, GlobalConfig, ModelSpec, Skill } from "@/core/bindings";
import type { ModelCatalogStatus } from "@/core/models";
import type { ThemePreference, ThemePreset } from "@/core/theme";

export interface ToolServices {
  catalog: {
    models: ModelSpec[];
    status: ModelCatalogStatus;
    /** The raw sync failure, shown through `describeAppError`. */
    error: unknown;
    syncing: boolean;
    sync: () => Promise<void>;
  };
  /** The model the open chat uses; the palette changes it. */
  activeModelId: string | null;
  selectModel: (modelId: string) => void;
  theme: {
    preference: ThemePreference;
    setPreference: (next: ThemePreference) => void;
    preset: ThemePreset;
    setPreset: (next: ThemePreset) => void;
  };
  saveConfig: (next: GlobalConfig) => Promise<true | { error: unknown }>;
  /** The skill the drawer marks as current when no task owns it yet. */
  selectedPresetId: string | null;
  applySkill: (skill: Skill) => void;
  toggleMute: (messageId: string, muted: boolean) => void;
  compactHistory: (instructions: string | null) => Promise<boolean>;
  listCompactionSegments: (conversationId: string) => Promise<CompactionSegment[]>;
  restoreCompactedSegment: (segmentId: string) => Promise<boolean>;
  workflowChanged: () => void;
}

export const ToolServicesContext = createContext<ToolServices | null>(null);

export function useToolServices(): ToolServices {
  const services = useContext(ToolServicesContext);
  if (!services) throw new Error("Tools render inside App, which provides ToolServicesContext");
  return services;
}
