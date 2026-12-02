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
      <DrawerBackdrop open={activeDrawer !== null} onClose={requestCloseTool} />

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
