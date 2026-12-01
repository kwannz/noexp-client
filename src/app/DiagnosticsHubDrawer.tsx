import { Activity, BarChart3, Bug } from "lucide-react";
import type { ReportContext } from "@/core/errors";
import type { ErrorHotspot } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useLayoutStore, type DiagnosticsHubTab } from "@/core/layoutStore";
import { Drawer, SegmentedControl } from "@/ui/primitives";
import { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { FeedbackDrawer } from "@/features/feedback/FeedbackDrawer";
import { MonitorDrawer } from "@/features/monitor/MonitorDrawer";

export interface DiagnosticsHubDrawerProps {
  open: boolean;
  onClose: () => void;
  onInspectRun: (runId: string) => void;
  onReportFromDiagnostics: (prefill: ReportContext) => void;
  onInspectHotspot: (hotspot: ErrorHotspot) => void;
  onReportHotspot: (hotspot: ErrorHotspot) => void;
  onOpenFeedbackInbox: () => void;
}

/**
 * Consolidated Diagnostics entry (M12 #7):
 * Composes Diagnostics trace/self-check, Activity Monitor, and Feedback inside
 * one tabbed drawer in `src/app/` while preserving zero cross-`features/` imports.
 */
export function DiagnosticsHubDrawer({
  open,
  onClose,
  onInspectRun,
  onReportFromDiagnostics,
  onInspectHotspot,
  onReportHotspot,
  onOpenFeedbackInbox,
}: DiagnosticsHubDrawerProps) {
  const { t } = useI18n();
  const activeTab = useLayoutStore((s) => s.diagnosticsTab);
  const setDiagnosticsTab = useLayoutStore((s) => s.setDiagnosticsTab);

  const handleTabChange = (next: DiagnosticsHubTab) => {
    setDiagnosticsTab(next);
    if (next === "trace") {
      void useDiagnosticsStore.getState().refresh();
    }
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("diag.title")}
      subtitle={t("diag.hubSubtitle")}
      widthClass="w-full sm:w-[620px]"
    >
      <div className="space-y-4">
        <div className="flex items-center justify-between gap-2 pb-1">
          <SegmentedControl<DiagnosticsHubTab>
            value={activeTab}
            onChange={handleTabChange}
            size="xs"
            className="w-full"
            options={[
              {
                value: "trace",
                label: t("diag.tab.trace"),
                icon: <Activity className="h-3.5 w-3.5 text-ink-secondary" />,
              },
              {
                value: "monitor",
                label: t("diag.tab.monitor"),
                icon: <BarChart3 className="h-3.5 w-3.5 text-accent-cool" />,
              },
              {
                value: "feedback",
                label: t("diag.tab.feedback"),
                icon: <Bug className="h-3.5 w-3.5 text-accent-rose" />,
              },
            ]}
          />
        </div>

        {activeTab === "trace" && (
          <DiagnosticsDrawer
            embedded
            open={open}
            onClose={onClose}
            onReportIssue={onReportFromDiagnostics}
          />
        )}

        {activeTab === "monitor" && (
          <MonitorDrawer
            embedded
            open={open}
            onClose={onClose}
            onInspectRun={onInspectRun}
            onInspectHotspot={onInspectHotspot}
            onReportHotspot={onReportHotspot}
            onOpenFeedbackInbox={onOpenFeedbackInbox}
          />
        )}

        {activeTab === "feedback" && (
          <FeedbackDrawer embedded open={open} onClose={onClose} />
        )}
      </div>
    </Drawer>
  );
}
