/**
 * UI-04 / ADR-010: the one list of tools in the app shell. Every tool has exactly one entry
 * (a TopNav menu item, a TopNav button, or a tab of the single right tool area); the TopNav
 * menus, the tool area tabs, the drawer layer and the keyboard shortcuts are all generated
 * from this list. Adding a tool means adding it here (and its words to the catalog).
 */
import type { ComponentType } from "react";
import {
  Activity,
  BookOpen,
  Bot,
  Brain,
  FileDiff,
  FolderOpen,
  Gauge,
  GitPullRequest,
  Globe,
  ListTodo,
  Monitor,
  Plug,
  Settings2,
  Shield,
  Sparkles,
  Terminal,
  type LucideIcon,
} from "lucide-react";
import type { TranslationKey } from "@/core/i18n";
import type { SplitPaneTab } from "@/core/layoutModel";
import { useLayoutStore, type DrawerId } from "@/core/layoutStore";
import { getActiveRunIdForConversation } from "@/core/runStore";
import { useChatStore } from "@/features/chat/store";
import { requestSettingsClose } from "@/features/settings/SettingsDrawer";
import { DiagnosticsHubDrawer } from "@/app/DiagnosticsHubDrawer";
import { TasksHubDrawer } from "@/app/TasksHubDrawer";
import { inspectRun } from "@/app/diagnosticsRouting";
import { useShellStore } from "@/app/shellStore";
import {
  BudgetTool,
  MemoryTool,
  PluginsTool,
  RolesTool,
  RulesTool,
  SettingsTool,
  SkillsTool,
  type DrawerToolProps,
} from "@/app/toolDrawers";

/** Capability groups of the information architecture (UI-04). */
export type ToolGroup = "workspace" | "run" | "memory" | "system";

/** Where a tool's single entry lives. */
export type ToolEntry = "tools-menu" | "system-menu" | "topnav-button" | "tool-area";

export interface ToolShortcut {
  /** `KeyboardEvent.key` pressed with Cmd (macOS) or Ctrl. */
  key: string;
  mac: string;
  other: string;
}

interface ToolBase {
  labelKey: TranslationKey;
  icon: LucideIcon;
  group: ToolGroup;
  shortcut?: ToolShortcut;
}

export interface DrawerTool extends ToolBase {
  id: DrawerId;
  opens: "drawer";
  entry: Exclude<ToolEntry, "tool-area">;
  component: ComponentType<DrawerToolProps>;
  /** What opening it from its entry does first (for example, which run or task it shows). */
  onEntry?: () => void;
  /** Closing asks the tool first (Settings guards unsaved changes); default closes at once. */
  requestClose?: () => void;
  afterClose?: () => void;
}

export interface ToolAreaTool extends ToolBase {
  id: SplitPaneTab;
  opens: "tool-area";
  entry: "tool-area";
  /** Only the desktop app can show it (native screen control). */
  desktopOnly?: boolean;
}

export type ToolDefinition = DrawerTool | ToolAreaTool;
export type ToolId = ToolDefinition["id"];

const activeConversationId = () => useShellStore.getState().mainSelection.id;

const TOOL_REGISTRY: readonly ToolDefinition[] = [
  // Right tool area (ADR-010: the single right-hand tool area), in tab order.
  { id: "files", opens: "tool-area", entry: "tool-area", group: "workspace", labelKey: "files.tab", icon: FolderOpen },
  { id: "diff", opens: "tool-area", entry: "tool-area", group: "workspace", labelKey: "nav.diffTab", icon: FileDiff },
  { id: "preview", opens: "tool-area", entry: "tool-area", group: "workspace", labelKey: "studio.title", icon: Sparkles },
  { id: "browser", opens: "tool-area", entry: "tool-area", group: "workspace", labelKey: "browser.tabName", icon: Globe },
  { id: "terminal", opens: "tool-area", entry: "tool-area", group: "workspace", labelKey: "nav.terminalShort", icon: Terminal },
  { id: "desktop", opens: "tool-area", entry: "tool-area", group: "workspace", labelKey: "computer.tabTitle", icon: Monitor, desktopOnly: true },
  { id: "review", opens: "tool-area", entry: "tool-area", group: "run", labelKey: "review.tabTitle", icon: GitPullRequest },
  // Drawers.
  {
    id: "skills", opens: "drawer", entry: "tools-menu", group: "workspace", labelKey: "nav.skillsTooltip", icon: BookOpen,
    component: SkillsTool, onEntry: () => useShellStore.getState().setSkillsOwner(activeConversationId()),
  },
  { id: "memory", opens: "drawer", entry: "tools-menu", group: "memory", labelKey: "nav.memoryTooltip", icon: Brain, component: MemoryTool },
  { id: "plugins", opens: "drawer", entry: "tools-menu", group: "system", labelKey: "nav.pluginsTooltip", icon: Plug, component: PluginsTool },
  { id: "tasks", opens: "drawer", entry: "topnav-button", group: "run", labelKey: "nav.tasksTooltip", icon: ListTodo, component: TasksHubDrawer },
  { id: "budget", opens: "drawer", entry: "topnav-button", group: "memory", labelKey: "nav.contextEmptyTooltip", icon: Gauge, component: BudgetTool },
  {
    id: "diagnostics", opens: "drawer", entry: "system-menu", group: "run", labelKey: "nav.diagnosticsTooltip", icon: Activity,
    component: DiagnosticsHubDrawer,
    onEntry: () => inspectRun(getActiveRunIdForConversation(activeConversationId())),
  },
  { id: "rules", opens: "drawer", entry: "system-menu", group: "system", labelKey: "nav.rulesItem", icon: Shield, component: RulesTool },
  { id: "roles", opens: "drawer", entry: "system-menu", group: "system", labelKey: "nav.rolesItem", icon: Bot, component: RolesTool },
  {
    id: "settings", opens: "drawer", entry: "topnav-button", group: "system", labelKey: "nav.settingsTooltip", icon: Settings2,
    component: SettingsTool, shortcut: { key: ",", mac: "⌘,", other: "Ctrl+," },
    requestClose: requestSettingsClose,
    afterClose: () => useChatStore.getState().clearPendingGatewaySends(),
  },
];

export const DRAWER_TOOLS = TOOL_REGISTRY.filter((tool): tool is DrawerTool => tool.opens === "drawer");

export function toolsWithEntry(entry: Exclude<ToolEntry, "tool-area">): DrawerTool[] {
  return DRAWER_TOOLS.filter((tool) => tool.entry === entry);
}

export function toolAreaTabs(desktopAvailable: boolean): ToolAreaTool[] {
  return TOOL_REGISTRY.filter((tool): tool is ToolAreaTool =>
    tool.opens === "tool-area" && (!tool.desktopOnly || desktopAvailable));
}

export function drawerTool(id: DrawerId): DrawerTool {
  const tool = DRAWER_TOOLS.find((candidate) => candidate.id === id);
  if (!tool) throw new Error(`Drawer ${id} is not in the tool registry`);
  return tool;
}

/** Opens a tool where it lives: a drawer, or its tab of the right tool area. */
export function openTool(id: ToolId) {
  const layout = useLayoutStore.getState();
  const tool = TOOL_REGISTRY.find((candidate) => candidate.id === id);
  if (tool?.opens === "tool-area") {
    layout.setSplitTab(tool.id);
    layout.setSplitOpen(true);
    return;
  }
  layout.collapseCompactSidebar();
  layout.openDrawer(id as DrawerId);
}

/** Opens Settings with the API key field focused (a send is waiting for a gateway). */
export function openSettingsForGateway() {
  openTool("settings");
  useShellStore.getState().requestApiKeyFocus();
}

/** Closes the open drawer at once (after the tool's own cleanup). */
export function closeTool() {
  const open = useLayoutStore.getState().activeDrawer;
  if (open) drawerTool(open).afterClose?.();
  useLayoutStore.getState().closeDrawer();
}

/** Closes the open drawer the way its tool wants (Settings may keep unsaved changes open). */
export function requestCloseTool() {
  const open = useLayoutStore.getState().activeDrawer;
  if (!open) return;
  const ask = drawerTool(open).requestClose;
  if (ask) ask();
  else closeTool();
}

/** What a drawer tool's single entry does: open it as the entry defines, or close it. */
export function toggleDrawerTool(id: DrawerId) {
  if (useLayoutStore.getState().activeDrawer === id) {
    requestCloseTool();
    return;
  }
  const tool = drawerTool(id);
  if (tool.onEntry) tool.onEntry();
  openTool(id);
}

export function toolForShortcut(e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; key: string }): DrawerTool | null {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey) return null;
  return DRAWER_TOOLS.find((tool) => tool.shortcut?.key === e.key) ?? null;
}
