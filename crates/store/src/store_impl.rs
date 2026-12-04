//! 职责：为 `SqliteStore` 实现精简后的 `kernel::Store` 端口，仅转发 `core` 所需的跨边界方法。
//! 边界与依赖：位于 `crates/store`，委托同 crate 的 `SqliteStore` 固有方法。
//! 核心不变量/约束：零额外业务逻辑，所有实现与 `SqliteStore` 固有方法严格一致。

use kernel::{
    AppResult, Attachment, BrowserControlState, CapabilityKind, CompactionSegment, Conversation,
    ConversationCapability, ConversationTreeView, CustomRoleConfig, GlobalConfig, GroupBot,
    GuardRuleException, MessageNode, MessageRole, PluginRecord, RunItem, RunItemsByMessage,
    RunTraceEvent, SitePermission, SshHostConfig, Store, StoredOutput, TokenUsage, UserGuardRule,
};

use crate::sqlite::SqliteStore;

impl Store for SqliteStore {
    fn get_config(&self) -> AppResult<GlobalConfig> {
        self.get_config()
    }
    fn get_conversation(&self, id: &str) -> AppResult<Conversation> {
        self.get_conversation(id)
    }
    fn get_message_node(&self, id: &str) -> AppResult<MessageNode> {
        self.get_message_node(id)
    }
    fn get_conversation_nodes(&self, id: &str) -> AppResult<Vec<MessageNode>> {
        self.get_conversation_nodes(id)
    }
    fn get_tree_view(&self, id: &str) -> AppResult<ConversationTreeView> {
        self.get_tree_view(id)
    }
    fn save_group_bots(&self, id: &str, bots: &[GroupBot]) -> AppResult<()> {
        self.save_group_bots(id, bots)
    }
    fn add_bot_reply(
        &self,
        id: &str,
        parent_id: &str,
        bot: &GroupBot,
        content: String,
    ) -> AppResult<MessageNode> {
        self.add_bot_reply(id, parent_id, bot, content)
    }
    fn add_message_branch(
        &self,
        id: &str,
        parent_id: Option<String>,
        role: MessageRole,
        model: Option<String>,
        content: String,
        reasoning: Option<String>,
        attachments: Vec<Attachment>,
        token_usage: Option<TokenUsage>,
    ) -> AppResult<MessageNode> {
        self.add_message_branch(
            id,
            parent_id,
            role,
            model,
            content,
            reasoning,
            attachments,
            token_usage,
        )
    }
    fn save_stored_output_for_conversation(
        &self,
        id: Option<&str>,
        entry: &StoredOutput,
    ) -> AppResult<StoredOutput> {
        self.save_stored_output_for_conversation(id, entry)
    }
    fn count_stored_outputs_for_conversation(&self, id: &str) -> AppResult<usize> {
        self.count_stored_outputs_for_conversation(id)
    }
    fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>> {
        self.list_ssh_profiles()
    }
    fn get_ssh_profile(&self, id: &str) -> AppResult<SshHostConfig> {
        self.get_ssh_profile(id)
    }
    fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig> {
        self.save_ssh_profile(profile)
    }
    fn delete_ssh_profile(&self, id: &str) -> AppResult<bool> {
        self.delete_ssh_profile(id)
    }
    fn list_compaction_segments(&self, id: &str) -> AppResult<Vec<CompactionSegment>> {
        self.list_compaction_segments(id)
    }
    fn save_compaction_segment(&self, segment: &CompactionSegment) -> AppResult<CompactionSegment> {
        self.save_compaction_segment(segment)
    }
    fn append_run_item(
        &self,
        msg_id: &str,
        run_id: &str,
        turn: u32,
        item: &RunItem,
    ) -> AppResult<()> {
        self.append_run_item(msg_id, run_id, turn, item)
    }
    fn run_items(&self, message_ids: &[&str]) -> AppResult<RunItemsByMessage> {
        self.run_items(message_ids)
    }
    fn append_run_trace(&self, event: &RunTraceEvent) -> AppResult<()> {
        self.append_run_trace(event)
    }
    fn list_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<RunTraceEvent>> {
        self.list_run_trace(run_id, conversation_id, limit)
    }
    fn list_site_permissions(&self, id: &str) -> AppResult<Vec<SitePermission>> {
        self.list_site_permissions(id)
    }
    fn grant_site_permission(&self, id: &str, origin: &str) -> AppResult<SitePermission> {
        self.grant_site_permission(id, origin)
    }
    fn list_conversation_capabilities(&self, id: &str) -> AppResult<Vec<ConversationCapability>> {
        self.list_conversation_capabilities(id)
    }
    fn grant_conversation_capability(
        &self,
        id: &str,
        capability: CapabilityKind,
    ) -> AppResult<ConversationCapability> {
        self.grant_conversation_capability(id, capability)
    }
    fn update_conversation_browser_state(
        &self,
        id: &str,
        profile_id: Option<Option<&str>>,
        state: Option<BrowserControlState>,
        space_id: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        self.update_conversation_browser_state(id, profile_id, state, space_id)
    }
    fn list_plugins(&self) -> AppResult<Vec<PluginRecord>> {
        self.list_plugins()
    }
    fn list_user_guard_rules(&self) -> AppResult<Vec<UserGuardRule>> {
        self.list_user_guard_rules()
    }
    fn save_user_guard_rule(&self, rule: &UserGuardRule) -> AppResult<UserGuardRule> {
        self.save_user_guard_rule(rule)
    }
    fn delete_user_guard_rule(&self, id: &str) -> AppResult<bool> {
        self.delete_user_guard_rule(id)
    }
    fn list_guard_rule_exceptions(&self) -> AppResult<Vec<GuardRuleException>> {
        self.list_guard_rule_exceptions()
    }
    fn save_guard_rule_exception(&self, ex: &GuardRuleException) -> AppResult<GuardRuleException> {
        self.save_guard_rule_exception(ex)
    }
    fn delete_guard_rule_exception(&self, id: &str) -> AppResult<bool> {
        self.delete_guard_rule_exception(id)
    }
    fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()> {
        self.reset_user_guard_rules_and_exceptions()
    }
    fn list_custom_roles(&self) -> AppResult<Vec<CustomRoleConfig>> {
        self.list_custom_roles()
    }
    fn save_custom_role(&self, role: &CustomRoleConfig) -> AppResult<CustomRoleConfig> {
        self.save_custom_role(role)
    }
    fn get_hook_approval(&self, workspace_root: &str) -> AppResult<Option<String>> {
        self.get_hook_approval(workspace_root)
    }
    fn save_hook_approval(&self, workspace_root: &str, config_sha256: &str) -> AppResult<()> {
        self.save_hook_approval(workspace_root, config_sha256)
    }
}
