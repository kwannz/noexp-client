/**
 * 职责：抽屉工具与浮层共享的顶层服务注入上下文（`UI-04` / `GTM-01`）。
 * 边界与依赖：归属 `src/app/`，仅依赖 `react` 与 `@/core/*` 类型，不持有业务状态。
 * 核心不变量/约束：由 `App.tsx` 单例提供（含唯一活跃 `NoexpAccount` 实例），确保设置抽屉与主界面共享同一账户与模型状态。
 */
import { createContext, useContext } from "react";
import type { NoexpAccount } from "@/core/account/useNoexpAccount";
import type { CompactionSegment, GlobalConfig, ModelSpec, Skill } from "@/core/bindings";
import type { ModelCatalogStatus } from "@/core/models";
import type { ThemePreference, ThemePreset } from "@/core/theme";

export interface ToolServices {
  account: NoexpAccount;
  catalog: {
    models: ModelSpec[];
    status: ModelCatalogStatus;
    error: unknown;
    syncing: boolean;
    sync: () => Promise<void>;
  };
  activeModelId: string | null;
  selectModel: (modelId: string) => void;
  theme: {
    preference: ThemePreference;
    setPreference: (next: ThemePreference) => void;
    preset: ThemePreset;
    setPreset: (next: ThemePreset) => void;
  };
  saveConfig: (next: GlobalConfig) => Promise<true | { error: unknown }>;
  selectedPresetId: string | null;
  applySkill: (skill: Skill) => void;
  useSystemSkill: (slashCommand: string) => void;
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
