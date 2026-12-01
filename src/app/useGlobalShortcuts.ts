import { useEffect } from "react";

export type EscapeSurfaceId =
  | "modelPalette"
  | "feedback"
  | "monitor"
  | "diagnostics"
  | "memory"
  | "plugins"
  | "rules"
  | "roles"
  | "skills"
  | "schedules"
  | "tasks"
  | "workspace"
  | "workflows"
  | "settings"
  | "ssh"
  | "budget"
  | "compactSplit"
  | "compactSidebar";

export interface EscapeStackState {
  modelPaletteOpen: boolean;
  feedbackDrawerOpen?: boolean;
  monitorDrawerOpen?: boolean;
  diagnosticsDrawerOpen?: boolean;
  memoryDrawerOpen?: boolean;
  pluginsDrawerOpen?: boolean;
  rulesDrawerOpen?: boolean;
  rolesDrawerOpen?: boolean;
  skillsDrawerOpen?: boolean;
  schedulesDrawerOpen?: boolean;
  tasksDrawerOpen?: boolean;
  workspaceDrawerOpen?: boolean;
  workflowsDrawerOpen?: boolean;
  settingsDrawerOpen: boolean;
  sshDrawerOpen: boolean;
  budgetDrawerOpen: boolean;
  isCompactViewport: boolean;
  splitOpen: boolean;
  sidebarOpen: boolean;
}

/**
 * Pure priority resolver for the top-most dismissible UI surface on Escape.
 * Never cancels an active run stream.
 */
export function resolveTopEscapeSurface(
  state: EscapeStackState,
): EscapeSurfaceId | null {
  if (state.modelPaletteOpen) return "modelPalette";
  if (state.feedbackDrawerOpen) return "feedback";
  if (state.monitorDrawerOpen) return "monitor";
  if (state.diagnosticsDrawerOpen) return "diagnostics";
  if (state.memoryDrawerOpen) return "memory";
  if (state.pluginsDrawerOpen) return "plugins";
  if (state.rulesDrawerOpen) return "rules";
  if (state.rolesDrawerOpen) return "roles";
  if (state.skillsDrawerOpen) return "skills";
  if (state.schedulesDrawerOpen) return "schedules";
  if (state.tasksDrawerOpen) return "tasks";
  if (state.workspaceDrawerOpen) return "workspace";
  if (state.workflowsDrawerOpen) return "workflows";
  if (state.settingsDrawerOpen) return "settings";
  if (state.sshDrawerOpen) return "ssh";
  if (state.budgetDrawerOpen) return "budget";
  if (state.isCompactViewport && state.splitOpen) return "compactSplit";
  if (state.isCompactViewport && state.sidebarOpen) return "compactSidebar";
  return null;
}

export interface UseGlobalShortcutsParams extends EscapeStackState {
  setModelPaletteOpen: (open: boolean) => void;
  setSettingsDrawerOpen: (open: boolean) => void;
  setSshDrawerOpen: (open: boolean) => void;
  setBudgetDrawerOpen: (open: boolean) => void;
  setDiagnosticsDrawerOpen?: (open: boolean) => void;
  setMemoryDrawerOpen?: (open: boolean) => void;
  setPluginsDrawerOpen?: (open: boolean) => void;
  setRulesDrawerOpen?: (open: boolean) => void;
  setRolesDrawerOpen?: (open: boolean) => void;
  setFeedbackDrawerOpen?: (open: boolean) => void;
  setMonitorDrawerOpen?: (open: boolean) => void;
  setSkillsDrawerOpen?: (open: boolean) => void;
  setSchedulesDrawerOpen?: (open: boolean) => void;
  setTasksDrawerOpen?: (open: boolean) => void;
  setWorkspaceDrawerOpen?: (open: boolean) => void;
  setWorkflowsDrawerOpen?: (open: boolean) => void;
  setSplitOpen: (open: boolean) => void;
  setSidebarOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  toggleSidebar: () => void;
  toggleSettingsDrawer: () => void;
  onNewChat: () => Promise<void>;
}

// Global keyboard shortcuts & unified top-most Escape stack
export function useGlobalShortcuts(params: UseGlobalShortcutsParams) {
  const {
    modelPaletteOpen,
    setModelPaletteOpen,
    settingsDrawerOpen,
    setSettingsDrawerOpen,
    sshDrawerOpen,
    setSshDrawerOpen,
    budgetDrawerOpen,
    setBudgetDrawerOpen,
    diagnosticsDrawerOpen,
    setDiagnosticsDrawerOpen,
    memoryDrawerOpen,
    setMemoryDrawerOpen,
    pluginsDrawerOpen,
    setPluginsDrawerOpen,
    rulesDrawerOpen,
    setRulesDrawerOpen,
    rolesDrawerOpen,
    setRolesDrawerOpen,
    feedbackDrawerOpen,
    setFeedbackDrawerOpen,
    monitorDrawerOpen,
    setMonitorDrawerOpen,
    skillsDrawerOpen,
    setSkillsDrawerOpen,
    schedulesDrawerOpen,
    setSchedulesDrawerOpen,
    tasksDrawerOpen,
    setTasksDrawerOpen,
    workspaceDrawerOpen,
    setWorkspaceDrawerOpen,
    workflowsDrawerOpen,
    setWorkflowsDrawerOpen,
    isCompactViewport,
    splitOpen,
    setSplitOpen,
    sidebarOpen,
    setSidebarOpen,
    toggleModelPalette,
    toggleSidebar,
    toggleSettingsDrawer,
    onNewChat,
  } = params;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        toggleModelPalette();
        return;
      }
      if (mod && e.shiftKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void onNewChat();
        return;
      }
      if (mod && (e.key.toLowerCase() === "b" || e.key === "\\")) {
        e.preventDefault();
        toggleSidebar();
        return;
      }
      if (mod && e.key === ",") {
        e.preventDefault();
        toggleSettingsDrawer();
        return;
      }
      if (e.key === "Escape") {
        const top = resolveTopEscapeSurface({
          modelPaletteOpen,
          feedbackDrawerOpen,
          monitorDrawerOpen,
          diagnosticsDrawerOpen,
          memoryDrawerOpen,
          pluginsDrawerOpen,
          rulesDrawerOpen,
          rolesDrawerOpen,
          skillsDrawerOpen,
          schedulesDrawerOpen,
          tasksDrawerOpen,
          workspaceDrawerOpen,
          workflowsDrawerOpen,
          settingsDrawerOpen,
          sshDrawerOpen,
          budgetDrawerOpen,
          isCompactViewport,
          splitOpen,
          sidebarOpen,
        });
        if (!top) return;

        const closeMap: Record<EscapeSurfaceId, (() => void) | undefined> = {
          modelPalette: () => setModelPaletteOpen(false),
          feedback: setFeedbackDrawerOpen
            ? () => setFeedbackDrawerOpen(false)
            : undefined,
          monitor: setMonitorDrawerOpen
            ? () => setMonitorDrawerOpen(false)
            : undefined,
          diagnostics: setDiagnosticsDrawerOpen
            ? () => setDiagnosticsDrawerOpen(false)
            : undefined,
          memory: setMemoryDrawerOpen
            ? () => setMemoryDrawerOpen(false)
            : undefined,
          plugins: setPluginsDrawerOpen
            ? () => setPluginsDrawerOpen(false)
            : undefined,
          rules: setRulesDrawerOpen ? () => setRulesDrawerOpen(false) : undefined,
          roles: setRolesDrawerOpen ? () => setRolesDrawerOpen(false) : undefined,
          skills: setSkillsDrawerOpen
            ? () => setSkillsDrawerOpen(false)
            : undefined,
          schedules: setSchedulesDrawerOpen
            ? () => setSchedulesDrawerOpen(false)
            : undefined,
          tasks: setTasksDrawerOpen ? () => setTasksDrawerOpen(false) : undefined,
          workspace: setWorkspaceDrawerOpen
            ? () => setWorkspaceDrawerOpen(false)
            : undefined,
          workflows: setWorkflowsDrawerOpen
            ? () => setWorkflowsDrawerOpen(false)
            : undefined,
          settings: () => setSettingsDrawerOpen(false),
          ssh: () => setSshDrawerOpen(false),
          budget: () => setBudgetDrawerOpen(false),
          compactSplit: () => setSplitOpen(false),
          compactSidebar: () => setSidebarOpen(false),
        };

        const closer = closeMap[top];
        if (closer) {
          e.preventDefault();
          closer();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    budgetDrawerOpen,
    diagnosticsDrawerOpen,
    feedbackDrawerOpen,
    isCompactViewport,
    memoryDrawerOpen,
    modelPaletteOpen,
    monitorDrawerOpen,
    onNewChat,
    pluginsDrawerOpen,
    rolesDrawerOpen,
    rulesDrawerOpen,
    schedulesDrawerOpen,
    setBudgetDrawerOpen,
    setDiagnosticsDrawerOpen,
    setFeedbackDrawerOpen,
    setMemoryDrawerOpen,
    setModelPaletteOpen,
    setMonitorDrawerOpen,
    setPluginsDrawerOpen,
    setRolesDrawerOpen,
    setRulesDrawerOpen,
    setSchedulesDrawerOpen,
    setSettingsDrawerOpen,
    setSidebarOpen,
    setSkillsDrawerOpen,
    setSplitOpen,
    setSshDrawerOpen,
    setTasksDrawerOpen,
    setWorkspaceDrawerOpen,
    setWorkflowsDrawerOpen,
    settingsDrawerOpen,
    sidebarOpen,
    skillsDrawerOpen,
    splitOpen,
    sshDrawerOpen,
    tasksDrawerOpen,
    workspaceDrawerOpen,
    workflowsDrawerOpen,
    toggleModelPalette,
    toggleSettingsDrawer,
    toggleSidebar,
  ]);
}
