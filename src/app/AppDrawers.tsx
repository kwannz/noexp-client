import type {
  CompactionSegment,
  ConversationTreeView,
  ErrorHotspot,
  GlobalConfig,
  ModelSpec,
  StoredOutput,
  Skill,
  SshConfigAlias,
  SshExecResult,
  SshHostConfig,
  SshHostSummary,
} from "@/core/bindings";
import type { ThreePartErrorView } from "@/core/errors";
import { useLayoutStore } from "@/core/layoutStore";
import type { ModelCatalogStatus } from "@/core/models";
import type { ThemePreference } from "@/core/theme";
import type { GatewayTestResult } from "@/core/transport";
import type { AuthRequiredNotice } from "@/core/transport/httpShell";
import { DrawerBackdrop } from "@/ui/primitives";
import { DiagnosticsHubDrawer } from "@/app/DiagnosticsHubDrawer";
import { ErrorToast, type ToastMessage } from "@/app/ErrorToast";
import { TasksHubDrawer } from "@/app/TasksHubDrawer";
import { ModelCommandPalette } from "@/features/models/ModelCommandPalette";
import { TokenBudgetDrawer } from "@/features/context/TokenBudgetDrawer";
import { SshDrawer } from "@/features/ssh/SshDrawer";
import { SettingsDrawer } from "@/features/settings/SettingsDrawer";
import { MemoryPalaceDrawer } from "@/features/memory/MemoryPalaceDrawer";
import { RulesDrawer } from "@/features/rules/RulesDrawer";
import { RolesDrawer } from "@/features/roles/RolesDrawer";
import { PluginsDrawer } from "@/features/plugins/PluginsDrawer";
import { SkillsDrawer } from "@/features/skills/SkillsDrawer";
import { DiffCheckpointDrawer } from "@/features/workspace/DiffCheckpointDrawer";
import { WebUnlockScreen } from "@/features/auth/WebUnlockScreen";

export interface AppDrawersProps {
  onCloseDrawer: () => void;
  onOpenRulesDrawer: () => void;
  onOpenRolesDrawer: () => void;
  onOpenPluginsDrawer: () => void;

  catalogModels: ModelSpec[];
  selectedModelId: string;
  pinnedModelIds: string[];
  customModelIds: string[];
  gatewayBaseUrl?: string;
  isLiveSynced: boolean;
  modelCatalogStatus: ModelCatalogStatus;
  modelCatalogError: string | null;
  onOpenSettings: () => void;
  onSelectModel: (modelId: string) => void;
  onTogglePinModel: (modelId: string) => void;
  onAddCustomModel: (model: ModelSpec) => void;
  onRemoveCustomModel: (modelId: string) => void;
  onSyncModels: () => Promise<void>;
  isSyncingModels: boolean;

  activeConvId: string | null;
  treeView: ConversationTreeView | null;
  onToggleMute: (msgId: string, muted: boolean) => void;
  onCompactHistory: () => Promise<void>;
  onListCompactionSegments: (conversationId: string) => Promise<CompactionSegment[]>;
  onRestoreCompactedSegment: (segmentId: string) => Promise<boolean>;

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
  onAddSshPortForward?: (
    profileId: string,
    localPort: number,
    remotePort: number,
  ) => Promise<void>;
  onCancelSshPortForward?: (
    profileId: string,
    localPort: number,
    remotePort: number,
  ) => Promise<void>;
  onOpenForwardInPreview?: (localPort: number) => void;
  onExecuteSshCommand: (
    profileId: string,
    command: string,
  ) => Promise<SshExecResult | null>;
  onCancelActiveRun?: () => Promise<void>;
  onFetchOffloadedRef: (refId: string) => Promise<StoredOutput | null>;

  settingsFocusApiKeyNonce?: number;
  showGatewaySendGuide?: boolean;
  config: GlobalConfig | null;
  theme: ThemePreference;
  onThemeChange: (next: ThemePreference) => void;
  onSaveConfig: (next: GlobalConfig) => Promise<boolean>;
  onTestConnection: (draftConfig: GlobalConfig) => Promise<GatewayTestResult>;

  onSelectConversation?: (conversationId: string) => void;
  onWorkflowChanged?: () => void;

  selectedPresetId: string | null;
  onApplySkill: (skill: Skill) => void;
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
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const setModelPaletteOpen = useLayoutStore((s) => s.setModelPaletteOpen);

  return (
    <>
      <ModelCommandPalette
        open={modelPaletteOpen}
        onClose={() => setModelPaletteOpen(false)}
        models={props.catalogModels}
        activeModelId={props.selectedModelId}
        pinnedModelIds={props.pinnedModelIds}
        customModelIds={props.customModelIds}
        gatewayBaseUrl={props.gatewayBaseUrl}
        isLiveSynced={props.isLiveSynced}
        catalogStatus={props.modelCatalogStatus}
        catalogError={props.modelCatalogError}
        onOpenSettings={props.onOpenSettings}
        onSelectModel={props.onSelectModel}
        onTogglePinModel={props.onTogglePinModel}
        onAddCustomModel={props.onAddCustomModel}
        onRemoveCustomModel={props.onRemoveCustomModel}
        onSyncModels={props.onSyncModels}
        isSyncingModels={props.isSyncingModels}
      />

      {/* Single shared backdrop for all slide-over drawers (M12 #6) */}
      <DrawerBackdrop
        open={activeDrawer !== null}
        onClose={props.onCloseDrawer}
      />

      <TokenBudgetDrawer
        open={activeDrawer === "budget"}
        onClose={props.onCloseDrawer}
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
        open={activeDrawer === "ssh"}
        onClose={props.onCloseDrawer}
        profiles={props.sshProfiles}
        activeProfileId={props.activeSshProfileId}
        onSelectProfile={props.onSelectSshProfile}
        onListConfigAliases={props.onListSshConfigAliases}
        onSaveProfile={props.onSaveSshProfile}
        onDeleteProfile={props.onDeleteSshProfile}
        onConnectProfile={props.onConnectSshProfile}
        onDisconnectProfile={props.onDisconnectSshProfile}
        onAddPortForward={props.onAddSshPortForward}
        onCancelPortForward={props.onCancelSshPortForward}
        onOpenForwardInPreview={props.onOpenForwardInPreview}
        onExecuteCommand={props.onExecuteSshCommand}
        onCancelActiveRun={props.onCancelActiveRun}
        onFetchOffloadedRef={props.onFetchOffloadedRef}
      />

      <SettingsDrawer
        open={activeDrawer === "settings"}
        onClose={props.onCloseDrawer}
        focusApiKeyNonce={props.settingsFocusApiKeyNonce}
        showGatewaySendGuide={props.showGatewaySendGuide}
        config={props.config}
        models={props.catalogModels}
        modelCatalogStatus={props.modelCatalogStatus}
        modelCatalogError={props.modelCatalogError}
        theme={props.theme}
        onThemeChange={props.onThemeChange}
        onSaveConfig={props.onSaveConfig}
        onSyncModels={props.onSyncModels}
        onTestConnection={props.onTestConnection}
        isSyncingModels={props.isSyncingModels}
        onOpenRules={props.onOpenRulesDrawer}
        onOpenRoles={props.onOpenRolesDrawer}
        onOpenPlugins={props.onOpenPluginsDrawer}
      />

      <MemoryPalaceDrawer
        open={activeDrawer === "memory"}
        onClose={props.onCloseDrawer}
        conversationId={props.activeConvId}
        onNotice={props.showToast}
      />

      <RulesDrawer
        open={activeDrawer === "rules"}
        onClose={props.onCloseDrawer}
        onNotice={props.showToast}
      />

      <RolesDrawer
        open={activeDrawer === "roles"}
        onClose={props.onCloseDrawer}
        onNotice={props.showToast}
      />

      <PluginsDrawer
        open={activeDrawer === "plugins"}
        onClose={props.onCloseDrawer}
        onNotice={props.showToast}
      />

      <DiagnosticsHubDrawer
        open={activeDrawer === "diagnostics"}
        onClose={props.onCloseDrawer}
        onInspectRun={props.onInspectRun}
        onReportFromDiagnostics={props.onReportFromDiagnostics}
        onInspectHotspot={props.onInspectHotspot}
        onReportHotspot={props.onReportHotspot}
        onOpenFeedbackInbox={props.onOpenFeedbackInbox}
      />

      <SkillsDrawer
        open={activeDrawer === "skills"}
        onClose={props.onCloseDrawer}
        activeSkillId={props.selectedPresetId}
        onApplySkill={props.onApplySkill}
        onSkillsChanged={props.onSkillsChanged}
      />

      <TasksHubDrawer
        open={activeDrawer === "tasks"}
        onClose={props.onCloseDrawer}
        activeConvId={props.activeConvId}
        onInspectRun={props.onInspectRun}
        onSelectConversation={props.onSelectConversation}
        onWorkflowChanged={props.onWorkflowChanged}
      />

      <DiffCheckpointDrawer
        open={activeDrawer === "workspace"}
        onClose={props.onCloseDrawer}
        conversationId={props.activeConvId}
      />

      <WebUnlockScreen
        open={props.webAuthNotice !== null}
        notice={props.webAuthNotice}
        onUnlocked={props.onWebAuthUnlocked}
      />

      <ErrorToast
        toast={props.toast}
        onDismiss={props.onDismissToast}
        onInspectRun={props.onInspectRun}
        onReportIssue={props.onReportErrorView}
        onOpenSettings={props.onOpenSettingsFromToast}
      />
    </>
  );
}
