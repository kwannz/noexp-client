/**
 * 职责：挂载全局模态框、抽屉与错误提示。
 * 边界与依赖：由工具注册表提供入口，实体全页在主区域单独挂载。
 * 核心不变量：设置使用自身模态遮罩；滑出抽屉共用唯一遮罩。
 */
import { useLayoutStore } from "@/core/layoutStore";
import { DrawerBackdrop } from "@/ui/primitives";
import { ErrorToast } from "@/app/ErrorToast";
import { inspectRun, reportErrorView } from "@/app/diagnosticsRouting";
import { useShellStore } from "@/app/shellStore";
import { DRAWER_TOOLS, closeTool, openSettingsForGateway, openTool, requestCloseTool } from "@/app/toolRegistry";
import { useToolServices } from "@/app/toolServices";
import { ModelCommandPalette } from "@/features/models/ModelCommandPalette";

/**
 * The overlay layer: the model palette, every drawer tool of the tool registry (UI-04) and the
 * toast. Nothing is passed in; each drawer reads its own data.
 */
export function AppDrawers() {
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const setModelPaletteOpen = useLayoutStore((s) => s.setModelPaletteOpen);
  const canChooseModel = useShellStore((s) => s.mainSelection.id !== null);
  const toast = useShellStore((s) => s.toast);
  const dismissToast = useShellStore((s) => s.dismissToast);
  const services = useToolServices();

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
        onOpenSettings={openSettingsForGateway}
      />
    </>
  );
}
