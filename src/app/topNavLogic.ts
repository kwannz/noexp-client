export interface TopNavGroupInput {
  skillsOpen: boolean;
  schedulesOpen: boolean;
  tasksOpen: boolean;
  memoryOpen: boolean;
  pluginsOpen: boolean;
  workflowsOpen: boolean;
  sshOpen: boolean;
  budgetOpen: boolean;
  diagnosticsOpen: boolean;
  monitorOpen: boolean;
  feedbackOpen: boolean;
  rulesOpen: boolean;
  rolesOpen: boolean;
  sshActive: boolean;
  sshError: boolean;
  runningBackgroundTasks: number;
}

export interface TopNavGroupIndicators {
  toolsActive: boolean;
  systemActive: boolean;
  toolsAttentionTone: "rose" | "cool" | "emerald" | null;
}

/**
 * Computes active and attention dot states for the consolidated Tools and System
 * TopNav dropdown menus so users never lose visibility into open drawers, SSH
 * sessions, or running background tasks.
 */
export function deriveTopNavGroupIndicators(
  input: TopNavGroupInput,
): TopNavGroupIndicators {
  const toolsActive =
    input.skillsOpen ||
    input.schedulesOpen ||
    input.tasksOpen ||
    input.memoryOpen ||
    input.pluginsOpen ||
    input.workflowsOpen ||
    input.sshOpen;

  const systemActive =
    input.budgetOpen ||
    input.diagnosticsOpen ||
    input.monitorOpen ||
    input.feedbackOpen ||
    input.rulesOpen ||
    input.rolesOpen;

  let toolsAttentionTone: "rose" | "cool" | "emerald" | null = null;
  if (input.sshError) {
    toolsAttentionTone = "rose";
  } else if (input.runningBackgroundTasks > 0) {
    toolsAttentionTone = "cool";
  } else if (input.sshActive) {
    toolsAttentionTone = "emerald";
  }

  return {
    toolsActive,
    systemActive,
    toolsAttentionTone,
  };
}

export type TopNavSystemMenuId =
  | "budget"
  | "diagnostics"
  | "monitor"
  | "feedback"
  | "rules"
  | "roles";

export interface TopNavSystemMenuEntry {
  id: TopNavSystemMenuId;
  active: boolean;
  badgeText?: string | null;
  onSelect: () => void;
}

export function buildTopNavSystemMenuEntries(input: {
  budgetOpen: boolean;
  budgetCompactLabel: string | null;
  onToggleBudgetDrawer: () => void;
  diagnosticsOpen: boolean;
  onToggleDiagnostics?: () => void;
  monitorOpen: boolean;
  onToggleMonitor?: () => void;
  feedbackOpen: boolean;
  onToggleFeedback?: () => void;
  rulesOpen: boolean;
  onOpenRules?: () => void;
  rolesOpen: boolean;
  onOpenRoles?: () => void;
}): TopNavSystemMenuEntry[] {
  const items: TopNavSystemMenuEntry[] = [
    {
      id: "budget",
      active: input.budgetOpen,
      badgeText: input.budgetCompactLabel,
      onSelect: input.onToggleBudgetDrawer,
    },
  ];
  if (input.onToggleDiagnostics) {
    items.push({
      id: "diagnostics",
      active: input.diagnosticsOpen,
      onSelect: input.onToggleDiagnostics,
    });
  }
  if (input.onToggleMonitor) {
    items.push({
      id: "monitor",
      active: input.monitorOpen,
      onSelect: input.onToggleMonitor,
    });
  }
  if (input.onToggleFeedback) {
    items.push({
      id: "feedback",
      active: input.feedbackOpen,
      onSelect: input.onToggleFeedback,
    });
  }
  if (input.onOpenRules) {
    items.push({
      id: "rules",
      active: input.rulesOpen,
      onSelect: input.onOpenRules,
    });
  }
  if (input.onOpenRoles) {
    items.push({
      id: "roles",
      active: input.rolesOpen,
      onSelect: input.onOpenRoles,
    });
  }
  return items;
}
