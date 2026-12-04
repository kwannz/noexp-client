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

macro_rules! forward_store {
    ($(fn $name:ident(&self $(, $arg:ident : $ty:ty)* $(,)?) -> $ret:ty;)+) => {
        impl Store for SqliteStore {
            $(fn $name(&self $(, $arg : $ty)*) -> $ret { self.$name($($arg),*) })+
        }
    };
}

forward_store! {
    fn get_config(&self) -> AppResult<GlobalConfig>;
    fn get_conversation(&self, id: &str) -> AppResult<Conversation>;
    fn get_message_node(&self, id: &str) -> AppResult<MessageNode>;
    fn get_conversation_nodes(&self, id: &str) -> AppResult<Vec<MessageNode>>;
    fn get_tree_view(&self, id: &str) -> AppResult<ConversationTreeView>;
    fn save_group_bots(&self, id: &str, bots: &[GroupBot]) -> AppResult<()>;
    fn add_bot_reply(&self, id: &str, parent_id: &str, bot: &GroupBot, content: String) -> AppResult<MessageNode>;
    fn add_message_branch(&self, id: &str, parent_id: Option<String>, role: MessageRole, model: Option<String>, content: String, reasoning: Option<String>, attachments: Vec<Attachment>, token_usage: Option<TokenUsage>) -> AppResult<MessageNode>;
    fn save_stored_output_for_conversation(&self, id: Option<&str>, entry: &StoredOutput) -> AppResult<StoredOutput>;
    fn count_stored_outputs_for_conversation(&self, id: &str) -> AppResult<usize>;
    fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>>;
    fn get_ssh_profile(&self, id: &str) -> AppResult<SshHostConfig>;
    fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig>;
    fn delete_ssh_profile(&self, id: &str) -> AppResult<bool>;
    fn list_compaction_segments(&self, id: &str) -> AppResult<Vec<CompactionSegment>>;
    fn save_compaction_segment(&self, segment: &CompactionSegment) -> AppResult<CompactionSegment>;
    fn append_run_item(&self, msg_id: &str, run_id: &str, turn: u32, item: &RunItem) -> AppResult<()>;
    fn run_items(&self, message_ids: &[&str]) -> AppResult<RunItemsByMessage>;
    fn append_run_trace(&self, event: &RunTraceEvent) -> AppResult<()>;
    fn list_run_trace(&self, run_id: Option<&str>, conversation_id: Option<&str>, limit: usize) -> AppResult<Vec<RunTraceEvent>>;
    fn list_site_permissions(&self, id: &str) -> AppResult<Vec<SitePermission>>;
    fn grant_site_permission(&self, id: &str, origin: &str) -> AppResult<SitePermission>;
    fn list_conversation_capabilities(&self, id: &str) -> AppResult<Vec<ConversationCapability>>;
    fn grant_conversation_capability(&self, id: &str, capability: CapabilityKind) -> AppResult<ConversationCapability>;
    fn update_conversation_browser_state(&self, id: &str, profile_id: Option<Option<&str>>, state: Option<BrowserControlState>, space_id: Option<Option<&str>>) -> AppResult<Conversation>;
    fn list_plugins(&self) -> AppResult<Vec<PluginRecord>>;
    fn list_user_guard_rules(&self) -> AppResult<Vec<UserGuardRule>>;
    fn save_user_guard_rule(&self, rule: &UserGuardRule) -> AppResult<UserGuardRule>;
    fn delete_user_guard_rule(&self, id: &str) -> AppResult<bool>;
    fn list_guard_rule_exceptions(&self) -> AppResult<Vec<GuardRuleException>>;
    fn save_guard_rule_exception(&self, ex: &GuardRuleException) -> AppResult<GuardRuleException>;
    fn delete_guard_rule_exception(&self, id: &str) -> AppResult<bool>;
    fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()>;
    fn list_custom_roles(&self) -> AppResult<Vec<CustomRoleConfig>>;
    fn save_custom_role(&self, role: &CustomRoleConfig) -> AppResult<CustomRoleConfig>;
    fn get_hook_approval(&self, workspace_root: &str) -> AppResult<Option<String>>;
    fn save_hook_approval(&self, workspace_root: &str, config_sha256: &str) -> AppResult<()>;
}
