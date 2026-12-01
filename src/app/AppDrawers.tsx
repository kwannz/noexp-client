import type {
  CompactionSegment,
  ConversationTreeView,
  ErrorHotspot,
  GlobalConfig,
  ModelSpec,
  OffloadedRef,
  ScenarioPreset,
  SshConfigAlias,
  SshExecResult,
  SshHostConfig,
  SshHostSummary,
} from "@/core/bindings";
import type { ThreePartErrorView } from "@/core/errors";
import type { ThemePreference, ThemePreset } from "@/core/theme";
import type { GatewayTestResult } from "@/core/transport";
import type { AuthRequiredNotice } from "@/core/transport/httpShell";
import { ErrorToast, type ToastMessage } from "@/app/ErrorToast";
import { ModelCommandPalette } from "@/features/models/ModelCommandPalette";
import { TokenBudgetDrawer } from "@/features/context/TokenBudgetDrawer";
import { SshDrawer } from "@/features/ssh/SshDrawer";
import { SettingsDrawer } from "@/features/settings/SettingsDrawer";
import { MemoryPalaceDrawer } from "@/features/memory/MemoryPalaceDrawer";
import { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";
import { RulesDrawer } from "@/features/rules/RulesDrawer";
import { RolesDrawer } from "@/features/roles/RolesDrawer";
import { PluginsDrawer } from "@/features/plugins/PluginsDrawer";
import { FeedbackDrawer } from "@/features/feedback/FeedbackDrawer";
import { MonitorDrawer } from "@/features/monitor/MonitorDrawer";
import { SkillsDrawer } from "@/features/skills/SkillsDrawer";
import { SchedulesDrawer } from "@/features/schedules/SchedulesDrawer";
import { TasksDrawer } from "@/features/tasks/TasksDrawer";
import { DiffCheckpointDrawer } from "@/features/workspace/DiffCheckpointDrawer";
import { WorkflowDrawer } from "@/features/workflows/WorkflowDrawer";
import { WebUnlockScreen } from "@/features/auth/WebUnlockScreen";

export interface AppDrawersProps {
  modelPaletteOpen: boolean;
  onCloseModelPalette: () => void;
  catalogModels: ModelSpec[];
  selectedModelId: string;
  pinnedModelIds: string[];
  customModelIds: string[];
  gatewayBaseUrl?: string;
  isLiveSynced: boolean;
  onSelectModel: (modelId: string) => void;
  onTogglePinModel: (modelId: string) => void;
  onAddCustomModel: (model: ModelSpec) => void;
  onRemoveCustomModel: (modelId: string) => void;
  onSyncModels: () => Promise<void>;
  isSyncingModels: boolean;

  budgetDrawerOpen: boolean;
  onCloseBudgetDrawer: () => void;
  activeConvId: string | null;
  treeView: ConversationTreeView | null;
  onToggleMute: (msgId: string, muted: boolean) => void;
  onCompactHistory: () => Promise<void>;
  onListCompactionSegments: (conversationId: string) => Promise<CompactionSegment[]>;
  onRestoreCompactedSegment: (segmentId: string) => Promise<boolean>;

  sshDrawerOpen: boolean;
  onCloseSshDrawer: () => void;
  sshProfiles: SshHostSummary[];
  activeSshProfileId: string | null;
  onSelectSshProfile: (id: string) => void;
  onListSshConfigAliases: () => Promise<SshConfigAlias[]>;
  onSaveSshProfile: (profile: SshHostConfig) => Promise<void>;
  onDeleteSshProfile: (profileId: string) => Promise<void>;
  onConnectSshProfile: (
    profileId: string,
    readOnlyMode: boolean,
  ) => Promise<void>;
  onDisconnectSshProfile: (profileId: string) => Promise<void>;
  onExecuteSshCommand: (
    profileId: string,
    command: string,
  ) => Promise<SshExecResult | null>;
  onCancelActiveRun?: () => Promise<void>;
  onFetchOffloadedRef: (refId: string) => Promise<OffloadedRef | null>;

  settingsDrawerOpen: boolean;
  onCloseSettingsDrawer: () => void;
  settingsFocusApiKeyNonce?: number;
  showGatewaySendGuide?: boolean;
  config: GlobalConfig | null;
  theme: ThemePreference;
  onThemeChange: (next: ThemePreference) => void;
  themePreset: ThemePreset;
  onThemePresetChange: (next: ThemePreset) => void;
  onSaveConfig: (next: GlobalConfig) => Promise<boolean>;
  onTestConnection: (draftConfig: GlobalConfig) => Promise<GatewayTestResult>;

  memoryDrawerOpen: boolean;
  onCloseMemoryDrawer: () => void;

  rulesDrawerOpen: boolean;
  onOpenRulesDrawer: () => void;
  onCloseRulesDrawer: () => void;

  rolesDrawerOpen: boolean;
  onOpenRolesDrawer: () => void;
  onCloseRolesDrawer: () => void;

  pluginsDrawerOpen: boolean;
  onOpenPluginsDrawer: () => void;
  onClosePluginsDrawer: () => void;

  workspaceDrawerOpen: boolean;
  onCloseWorkspaceDrawer: () => void;

  workflowsDrawerOpen: boolean;
  onCloseWorkflowsDrawer: () => void;
  onSelectConversation?: (conversationId: string) => void;
  onWorkflowChanged?: () => void;

  selectedPresetId: string | null;
  onApplySkill: (skill: ScenarioPreset) => void;
  onSkillsChanged: () => void;

  showToast: (text: string) => void;
  toast: ToastMessage | null;
  onDismissToast: () => void;
  onInspectRun: (runId: string) => void;
  onReportErrorView: (view: ThreePartErrorView) => void;
  onOpenSettingsFromToast?: () => void;
  onReportFromDiagnostics: (prefill: {
    runId?: string | null;
    errorCode?: string | null;
  }) => void;
  onInspectHotspot: (hotspot: ErrorHotspot) => void;
  onReportHotspot: (hotspot: ErrorHotspot) => void;
  onOpenFeedbackInbox: () => void;
  webAuthNotice: AuthRequiredNotice | null;
  onWebAuthUnlocked: (csrfToken: string) => void;
}

export function AppDrawers(props: AppDrawersProps) {
  return (
    <>
      <ModelCommandPalette
        open={props.modelPaletteOpen}
        onClose={props.onCloseModelPalette}
        models={props.catalogModels}
        activeModelId={props.selectedModelId}
        pinnedModelIds={props.pinnedModelIds}
        customModelIds={props.customModelIds}
        gatewayBaseUrl={props.gatewayBaseUrl}
        isLiveSynced={props.isLiveSynced}
        onSelectModel={props.onSelectModel}
        onTogglePinModel={props.onTogglePinModel}
        onAddCustomModel={props.onAddCustomModel}
        onRemoveCustomModel={props.onRemoveCustomModel}
        onSyncModels={props.onSyncModels}
        isSyncingModels={props.isSyncingModels}
      />

      <TokenBudgetDrawer
        open={props.budgetDrawerOpen}
        onClose={props.onCloseBudgetDrawer}
        conversationId={props.activeConvId}
        budget={props.treeView?.budget ?? null}
        rollingSummary={props.treeView?.conversation.rollingSummary ?? null}
        activePath={props.treeView?.activePath ?? []}
        onToggleMute={props.onToggleMute}
        onCompactHistory={props.onCompactHistory}
        onListCompactionSegments={props.onListCompactionSegments}
        onRestoreCompactedSegment={props.onRestoreCompactedSegment}
      />

      <SshDrawer
        open={props.sshDrawerOpen}
        onClose={props.onCloseSshDrawer}
        profiles={props.sshProfiles}
        activeProfileId={props.activeSshProfileId}
        onSelectProfile={props.onSelectSshProfile}
        onListConfigAliases={props.onListSshConfigAliases}
        onSaveProfile={props.onSaveSshProfile}
        onDeleteProfile={props.onDeleteSshProfile}
        onConnectProfile={props.onConnectSshProfile}
        onDisconnectProfile={props.onDisconnectSshProfile}
        onExecuteCommand={props.onExecuteSshCommand}
        onCancelActiveRun={props.onCancelActiveRun}
        onFetchOffloadedRef={props.onFetchOffloadedRef}
      />

      <SettingsDrawer
        open={props.settingsDrawerOpen}
        onClose={props.onCloseSettingsDrawer}
        focusApiKeyNonce={props.settingsFocusApiKeyNonce}
        showGatewaySendGuide={props.showGatewaySendGuide}
        config={props.config}
        models={props.catalogModels}
        theme={props.theme}
        onThemeChange={props.onThemeChange}
        themePreset={props.themePreset}
        onThemePresetChange={props.onThemePresetChange}
        onSaveConfig={props.onSaveConfig}
        onSyncModels={props.onSyncModels}
        onTestConnection={props.onTestConnection}
        isSyncingModels={props.isSyncingModels}
        onOpenRules={props.onOpenRulesDrawer}
        onOpenRoles={props.onOpenRolesDrawer}
        onOpenPlugins={props.onOpenPluginsDrawer}
      />

      <MemoryPalaceDrawer
        open={props.memoryDrawerOpen}
        onClose={props.onCloseMemoryDrawer}
        conversationId={props.activeConvId}
        onNotice={props.showToast}
      />

      <RulesDrawer
        open={props.rulesDrawerOpen}
        onClose={props.onCloseRulesDrawer}
        onNotice={props.showToast}
      />

      <RolesDrawer
        open={props.rolesDrawerOpen}
        onClose={props.onCloseRolesDrawer}
        onNotice={props.showToast}
      />

      <PluginsDrawer
        open={props.pluginsDrawerOpen}
        onClose={props.onClosePluginsDrawer}
        onNotice={props.showToast}
      />

      <DiagnosticsDrawer onReportIssue={props.onReportFromDiagnostics} />

      <MonitorDrawer
        onInspectRun={props.onInspectRun}
        onInspectHotspot={props.onInspectHotspot}
        onReportHotspot={props.onReportHotspot}
        onOpenFeedbackInbox={props.onOpenFeedbackInbox}
      />

      <FeedbackDrawer />

      <SkillsDrawer
        activeSkillId={props.selectedPresetId}
        onApplySkill={props.onApplySkill}
        onSkillsChanged={props.onSkillsChanged}
      />

      <SchedulesDrawer
        activeConversationId={props.activeConvId}
        onInspectRun={props.onInspectRun}
      />

      <TasksDrawer onInspectRun={props.onInspectRun} />

      <DiffCheckpointDrawer
        open={props.workspaceDrawerOpen}
        onClose={props.onCloseWorkspaceDrawer}
        conversationId={props.activeConvId}
      />

      <WorkflowDrawer
        open={props.workflowsDrawerOpen}
        onClose={props.onCloseWorkflowsDrawer}
        conversationId={props.activeConvId}
        onOpenTrace={(runId) => {
          if (runId) props.onInspectRun(runId);
        }}
        onSelectConversation={props.onSelectConversation}
        onWorkflowChanged={() => props.onWorkflowChanged?.()}
      />

      <WebUnlockScreen
        open={props.webAuthNotice !== null}
        notice={props.webAuthNotice}
        onUnlocked={props.onWebAuthUnlocked}
      />

      <ErrorToast
        toast={props.webAuthNotice === null ? props.toast : null}
        onDismiss={props.onDismissToast}
        onInspectRun={props.onInspectRun}
        onReportIssue={props.onReportErrorView}
        onOpenSettings={props.onOpenSettingsFromToast}
      />
    </>
  );
}
