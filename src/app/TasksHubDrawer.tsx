import { Activity, CalendarClock, ListTodo } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { useLayoutStore, type TasksHubTab } from "@/core/layoutStore";
import { Drawer, SegmentedControl } from "@/ui/primitives";
import { SchedulesDrawer } from "@/features/schedules/SchedulesDrawer";
import { TasksDrawer } from "@/features/tasks/TasksDrawer";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { isGatewayConfigured } from "@/core/transport";
import { WorkflowDrawer } from "@/features/workflows/WorkflowDrawer";
import {
  partitionBackgroundJobs,
  useWorkflowStore,
} from "@/features/workflows/store";
import { inspectRun } from "@/app/diagnosticsRouting";
import { selectActiveConversationId, useShellStore } from "@/app/shellStore";
import { useToolServices } from "@/app/toolServices";

export interface TasksHubDrawerProps {
  open: boolean;
  onClose: () => void;
}

/**
 * Consolidated Tasks entry (M12 #7):
 * Composes Todos/Work Tasks, Plan-First Workflows + Background Jobs, and
 * Scheduled Jobs inside one tabbed drawer in `src/app/` with zero cross-`features/` imports.
 */
export function TasksHubDrawer({ open, onClose }: TasksHubDrawerProps) {
  const { t } = useI18n();
  const activeConvId = useShellStore(selectActiveConversationId);
  const activeTree = useChatStore((s) => (activeConvId ? s.trees[activeConvId] ?? null : null));
  // CREAO-12: the open chat's unsent text can start a plan, and a plan runs only with a gateway.
  const mainDraft = useChatStore((s) => selectChatDraft(s, activeConvId).text);
  const gatewayReady = useShellStore((s) => isGatewayConfigured(s.config));
  const { workflowChanged, catalog } = useToolServices();
  const activeTab = useLayoutStore((s) => s.tasksTab);
  const setTasksTab = useLayoutStore((s) => s.setTasksTab);
  const backgroundJobs = useWorkflowStore((s) => s.backgroundJobs);
  const activeBgCount = partitionBackgroundJobs(backgroundJobs).active.length;

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("tasks.hubTitle")}
      subtitle={t("tasks.hubSubtitle")}
      widthClass="w-full sm:w-[620px]"
    >
      <div className="space-y-4">
        <div className="flex items-center justify-between gap-2 pb-1">
          <SegmentedControl<TasksHubTab>
            value={activeTab}
            onChange={setTasksTab}
            size="xs"
            className="w-full"
            options={[
              {
                value: "tasks",
                label: t("tasks.tab.tasks"),
                icon: <ListTodo className="h-3.5 w-3.5 text-accent-emerald" />,
              },
              {
                value: "workflows",
                label: t("tasks.tab.workflows"),
                icon: <Activity className="h-3.5 w-3.5 text-accent-cool" />,
                dotColor: activeBgCount > 0 ? "bg-accent-cool" : undefined,
                dotPulse: activeBgCount > 0,
              },
              {
                value: "schedules",
                label: t("tasks.tab.schedules"),
                icon: <CalendarClock className="h-3.5 w-3.5 text-accent-warm" />,
              },
            ]}
          />
        </div>

        {activeTab === "tasks" && (
          <TasksDrawer
            embedded
            open={open}
            onClose={onClose}
            onInspectRun={inspectRun}
          />
        )}

        {activeTab === "workflows" && (
          <WorkflowDrawer
            embedded
            open={open}
            onClose={onClose}
            conversationId={activeConvId}
            mainDraft={mainDraft}
            gatewayReady={gatewayReady}
            onOpenTrace={inspectRun}
            onWorkflowChanged={() => workflowChanged()}
          />
        )}

        {activeTab === "schedules" && (
          <SchedulesDrawer
            embedded
            open={open}
            onClose={onClose}
            activeConversationId={activeConvId}
            activeTree={activeTree}
            models={catalog.models}
            onInspectRun={inspectRun}
          />
        )}
      </div>
    </Drawer>
  );
}
