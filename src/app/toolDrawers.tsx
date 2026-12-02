/**
 * UI-04: each drawer tool as the tool registry renders it, taking only `open` and `onClose`.
 * Its data comes from the stores and its App-owned actions from `useToolServices`.
 */
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";
import { TokenBudgetDrawer } from "@/features/context/TokenBudgetDrawer";
import { MemoryPalaceDrawer } from "@/features/memory/MemoryPalaceDrawer";
import { PluginsDrawer } from "@/features/plugins/PluginsDrawer";
import { RolesDrawer } from "@/features/roles/RolesDrawer";
import { RulesDrawer } from "@/features/rules/RulesDrawer";
import { DesktopUpdateProvider } from "@/features/settings/DesktopUpdates";
import { SettingsDrawer } from "@/features/settings/SettingsDrawer";
import { SkillsDrawer } from "@/features/skills/SkillsDrawer";
import { selectActiveConversationId, useShellStore, useShowToast } from "@/app/shellStore";
import { useToolServices } from "@/app/toolServices";

export interface DrawerToolProps {
  open: boolean;
  onClose: () => void;
}

export function BudgetTool({ open, onClose }: DrawerToolProps) {
  const conversationId = useShellStore(selectActiveConversationId);
  const tree = useChatStore((s) => (conversationId ? s.trees[conversationId] ?? null : null));
  const services = useToolServices();
  return (
    <TokenBudgetDrawer
      open={open}
      onClose={onClose}
      conversationId={conversationId}
      budget={tree?.budget ?? null}
      rollingSummary={tree?.conversation.rollingSummary ?? null}
      activePath={tree?.activePath ?? []}
      onToggleMute={services.toggleMute}
      onCompactHistory={services.compactHistory}
      onListCompactionSegments={services.listCompactionSegments}
      onRestoreCompactedSegment={services.restoreCompactedSegment}
    />
  );
}

export function SettingsTool({ open, onClose }: DrawerToolProps) {
  const config = useShellStore((s) => s.config);
  const focusApiKeyNonce = useShellStore((s) => s.settingsFocusApiKeyNonce);
  const showGatewaySendGuide = useChatStore((s) => Object.keys(s.pendingGatewaySends).length > 0);
  const { catalog, theme, saveConfig } = useToolServices();
  return (
    <DesktopUpdateProvider settingsOpen={open}>
      <SettingsDrawer
        open={open}
        onClose={onClose}
        isSyncingModels={catalog.syncing}
        focusApiKeyNonce={focusApiKeyNonce}
        showGatewaySendGuide={showGatewaySendGuide}
        config={config}
        models={catalog.models}
        modelCatalogStatus={catalog.status}
        modelCatalogError={catalog.error}
        theme={theme.preference}
        onThemeChange={theme.setPreference}
        themePreset={theme.preset}
        onThemePresetChange={theme.setPreset}
        onSaveConfig={saveConfig}
        onAccountConfigChanged={(next) => { useShellStore.getState().setConfig(next); if (next.hasApiKey) void catalog.sync(); }}
        onSyncModels={catalog.sync}
        onTestConnection={ipc.testGatewayConnection}
      />
    </DesktopUpdateProvider>
  );
}

export function MemoryTool({ open, onClose }: DrawerToolProps) {
  const conversationId = useShellStore(selectActiveConversationId);
  const showToast = useShowToast();
  return <MemoryPalaceDrawer open={open} onClose={onClose} conversationId={conversationId} onNotice={showToast} />;
}

export function RulesTool({ open, onClose }: DrawerToolProps) {
  const showToast = useShowToast();
  return <RulesDrawer open={open} onClose={onClose} onNotice={showToast} />;
}

export function RolesTool({ open, onClose }: DrawerToolProps) {
  const showToast = useShowToast();
  return <RolesDrawer open={open} onClose={onClose} onNotice={showToast} />;
}

export function PluginsTool({ open, onClose }: DrawerToolProps) {
  const showToast = useShowToast();
  return <PluginsDrawer open={open} onClose={onClose} onNotice={showToast} />;
}

export function SkillsTool({ open, onClose }: DrawerToolProps) {
  const owner = useShellStore((s) => s.skillsOwner);
  const { selectedPresetId, applySkill } = useToolServices();
  const ownerSkillId = useChatStore((s) => (owner ? s.trees[owner]?.conversation.skillId ?? null : null));
  return (
    <SkillsDrawer
      open={open}
      onClose={onClose}
      activeSkillId={owner ? ownerSkillId : selectedPresetId}
      onApplySkill={applySkill}
    />
  );
}
