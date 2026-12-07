/**
 * 职责：应用覆盖层组装根，挂载 `ModelCommandPalette`（并从 `TOOL_REGISTRY` 注入 `quickActions`）、全部工具抽屉与全局错误 Toast。
 * 边界与依赖：位于 `src/app/` 组装层，单向引用 `src/core/*`、`src/ui/*` 与 `src/features/models/*`，保持 `src/features/*` 零反向依赖 `src/app/*`。
 * 核心不变量/约束：共享单一 `DrawerBackdrop` 与互斥覆盖层状态（`useLayoutStore`）；所有工具入口与快捷键展示统一源自 `toolRegistry`。
 */
import { useMemo } from "react";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { isTauriRuntime } from "@/core/transport";
import { formatShortcut } from "@/ui/platform";
import { DrawerBackdrop } from "@/ui/primitives";
import type { CommandPaletteAction } from "@/ui/useCommandList";
import { ErrorToast } from "@/app/ErrorToast";
import { inspectRun, quickReportErrorView, reportErrorView } from "@/app/diagnosticsRouting";
import { useShellStore } from "@/app/shellStore";
import {
  DRAWER_TOOLS,
  SURFACE_TOOLS,
  closeTool,
  openSettingsForGateway,
  openTool,
  requestCloseTool,
  toggleTool,
  toolAreaTabs,
} from "@/app/toolRegistry";
import { useToolServices } from "@/app/toolServices";
import { ModelCommandPalette } from "@/features/models/ModelCommandPalette";

/**
 * The overlay layer: the model palette, every drawer tool of the tool registry (UI-04) and the
 * toast. Nothing is passed in; each drawer reads its own data.
 */
export function AppDrawers() {
  const { t } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const setModelPaletteOpen = useLayoutStore((s) => s.setModelPaletteOpen);
  const canChooseModel = useShellStore((s) => s.mainSelection.id !== null);
  const toast = useShellStore((s) => s.toast);
  const dismissToast = useShellStore((s) => s.dismissToast);
  const services = useToolServices();
  const accountEmail = services.account?.summary?.email?.trim() || null;
  const desktopAvailable = isTauriRuntime();

  const quickActions = useMemo<CommandPaletteAction[]>(() => {
    const areaActions: CommandPaletteAction[] = toolAreaTabs(desktopAvailable).map((tool) => {
      const Icon = tool.icon;
      return {
        id: tool.id,
        label: t(tool.labelKey),
        keywords: tool.id === "review" ? [tool.id, "diff", "git", "changes"] : [tool.id],
        shortcut: tool.shortcut ? formatShortcut(tool.shortcut.mac, tool.shortcut.other) : undefined,
        icon: <Icon aria-hidden="true" className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.6} />,
        onRun: () => openTool(tool.id),
      };
    });
    const drawerActions: CommandPaletteAction[] = SURFACE_TOOLS.map((tool) => {
      const Icon = tool.icon;
      return {
        id: tool.id,
        label: t(tool.labelKey),
        keywords: [tool.id],
        shortcut: tool.shortcut ? formatShortcut(tool.shortcut.mac, tool.shortcut.other) : undefined,
        icon: <Icon aria-hidden="true" className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.6} />,
        onRun: () => toggleTool(tool.id),
      };
    });
    return [...areaActions, ...drawerActions];
  }, [desktopAvailable, t]);

  return (
    <>
      <ModelCommandPalette
        open={modelPaletteOpen}
        onClose={() => setModelPaletteOpen(false)}
        models={services.catalog.models}
        activeModelId={services.activeModelId}
        canChoose={canChooseModel}
        onSelect={services.selectModel}
        catalogStatus={services.catalog.status}
        catalogError={services.catalog.error}
        onOpenSettings={() => openTool("settings")}
        onSyncModels={services.catalog.sync}
        quickActions={quickActions}
      />

      {/* Single shared backdrop for all slide-over drawers (M12 #6) */}
      <DrawerBackdrop open={activeDrawer !== null && activeDrawer !== "settings"} onClose={requestCloseTool} />

      {DRAWER_TOOLS.map(({ id, component: Tool }) => (
        <Tool key={id} open={activeDrawer === id} onClose={closeTool} />
      ))}

      <ErrorToast
        toast={toast}
        onDismiss={dismissToast}
        onInspectRun={inspectRun}
        onReportIssue={reportErrorView}
        onQuickReport={(view) => { void quickReportErrorView(view, { accountEmail }); }}
        onOpenSettings={openSettingsForGateway}
      />
    </>
  );
}
