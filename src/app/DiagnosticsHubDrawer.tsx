import { Activity, BarChart3, Bug } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { useLayoutStore, type DiagnosticsHubTab } from "@/core/layoutStore";
import { Drawer, SegmentedControl } from "@/ui/primitives";
import { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { FeedbackDrawer } from "@/features/feedback/FeedbackDrawer";
import { MonitorDrawer } from "@/features/monitor/MonitorDrawer";
import {
  inspectHotspot,
  inspectRun,
  openFeedbackInbox,
  reportFromDiagnostics,
  reportHotspot,
} from "@/app/diagnosticsRouting";

export interface DiagnosticsHubDrawerProps {
  open: boolean;
  onClose: () => void;
}

/**
 * Consolidated Diagnostics entry (M12 #7):
 * Composes Diagnostics trace/self-check, Activity Monitor, and Feedback inside
 * one tabbed drawer in `src/app/` while preserving zero cross-`features/` imports.
 */
export function DiagnosticsHubDrawer({ open, onClose }: DiagnosticsHubDrawerProps) {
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
            onReportIssue={reportFromDiagnostics}
          />
        )}

        {activeTab === "monitor" && (
          <MonitorDrawer
            embedded
            open={open}
            onClose={onClose}
            onInspectRun={inspectRun}
            onInspectHotspot={inspectHotspot}
            onReportHotspot={reportHotspot}
            onOpenFeedbackInbox={openFeedbackInbox}
          />
        )}

        {activeTab === "feedback" && (
          <FeedbackDrawer embedded open={open} onClose={onClose} />
        )}
      </div>
    </Drawer>
  );
}
