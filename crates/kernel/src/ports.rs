//! 职责：定义跨 crate 共享的 8 大边界端口 trait（`Store`、`ModelClient`、`MemoryStore`、`BrowserDriver`、`SshDriver`、`HealthProbe`、`WorkspaceHost`、`CredentialProvider`）。
//! 边界与依赖：位于 `crates/kernel`，仅依赖 `kernel` 内部 DTO，被 `core`/`store`/`net`/`drivers`/`app` 实现或消费。
//! 核心不变量/约束：仅保留跨 crate 动态分发的最小方法集（`app` 直接调用 `SqliteStore` 固有方法）；默认方法严禁返回字面量替身（规则 18）。

use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

use crate::error::{AppError, AppResult};
use crate::events::{ModelStreamRequest, SshRawOutput, StreamAttemptError, StreamAttemptOutput};
use crate::group::GroupBot;
use crate::pi::GatewayCredentials;
use crate::run_items::{RunItem, RunItemsByMessage};
use crate::trace::RunTraceEvent;
use crate::types::{
    Attachment, BrowserAction, BrowserControlState, BrowserExecResult, BrowserHandOffInfo,
    BrowserProfileInfo, BrowserSpaceState, BrowserSpaceStatus, CapabilityKind, CompactionSegment,
    Conversation, ConversationCapability, ConversationTreeView, CustomRoleConfig, GitCheckpoint,
    GlobalConfig, GuardRuleException, MemoryEntry, MemorySearchHit, MessageNode, MessageRole,
    ModelSpec, PluginRecord, SitePermission, SshConfigAlias, SshHostConfig, SshHostState,
    SshPortForward, StoredOutput, StructuredDiff, TerminalExecRequest, TerminalExecResult,
    TokenUsage, UserGuardRule, WorkspaceStatus,
};

/// The persisted nonce belongs to one managed directory reservation and follows its owner.
#[derive(Clone, Copy)]
pub enum WorkspaceProvisionStep {
    Publish([u8; 16]),
    RemoveReceipt([u8; 16]),
    Discard([u8; 16]),
}

/// Output buffered by a running assistant at the instant a side chat is opened.
#[derive(Debug, Clone)]
pub struct StreamingMessageSnapshot {
    pub message_id: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub reasoning_duration_ms: Option<u64>,
    pub token_usage: Option<TokenUsage>,
}

/// 1. Narrow storage port for `crates/core` (`app` calls `SqliteStore` inherent methods directly).
pub trait Store: Send + Sync {
    fn get_config(&self) -> AppResult<GlobalConfig>;
    fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation>;
    fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode>;
    fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>>;
    fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView>;
    fn save_group_bots(&self, conversation_id: &str, bots: &[GroupBot]) -> AppResult<()>;
    fn add_bot_reply(
        &self,
        conversation_id: &str,
        parent_id: &str,
        bot: &GroupBot,
        content: String,
    ) -> AppResult<MessageNode>;
    #[allow(clippy::too_many_arguments)]
    fn add_message_branch(
        &self,
        conversation_id: &str,
        parent_id: Option<String>,
        role: MessageRole,
        model: Option<String>,
        content: String,
        reasoning: Option<String>,
        attachments: Vec<Attachment>,
        token_usage: Option<TokenUsage>,
    ) -> AppResult<MessageNode>;
    fn save_stored_output_for_conversation(
        &self,
        conversation_id: Option<&str>,
        entry: &StoredOutput,
    ) -> AppResult<StoredOutput>;
    fn count_stored_outputs_for_conversation(&self, conversation_id: &str) -> AppResult<usize>;
    fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>>;
    fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshHostConfig>;
    fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig>;
    fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool>;
    fn list_compaction_segments(&self, conversation_id: &str) -> AppResult<Vec<CompactionSegment>>;
    fn save_compaction_segment(&self, segment: &CompactionSegment) -> AppResult<CompactionSegment>;
    fn append_run_item(
        &self,
        message_id: &str,
        run_id: &str,
        turn: u32,
        item: &RunItem,
    ) -> AppResult<()>;
    fn run_items(&self, message_ids: &[&str]) -> AppResult<RunItemsByMessage>;
    fn append_run_trace(&self, event: &RunTraceEvent) -> AppResult<()>;
    fn list_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<RunTraceEvent>>;
    fn list_site_permissions(&self, conversation_id: &str) -> AppResult<Vec<SitePermission>>;
    fn grant_site_permission(
        &self,
        conversation_id: &str,
        origin: &str,
    ) -> AppResult<SitePermission>;
    fn list_conversation_capabilities(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<ConversationCapability>>;
    fn grant_conversation_capability(
        &self,
        conversation_id: &str,
        capability: CapabilityKind,
    ) -> AppResult<ConversationCapability>;
    fn update_conversation_browser_state(
        &self,
        conversation_id: &str,
        profile_id: Option<Option<&str>>,
        state: Option<BrowserControlState>,
        space_id: Option<Option<&str>>,
    ) -> AppResult<Conversation>;
    fn list_plugins(&self) -> AppResult<Vec<PluginRecord>>;
    fn list_user_guard_rules(&self) -> AppResult<Vec<UserGuardRule>>;
    fn save_user_guard_rule(&self, rule: &UserGuardRule) -> AppResult<UserGuardRule>;
    fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool>;
    fn list_guard_rule_exceptions(&self) -> AppResult<Vec<GuardRuleException>>;
    fn save_guard_rule_exception(&self, ex: &GuardRuleException) -> AppResult<GuardRuleException>;
    fn delete_guard_rule_exception(&self, exception_id: &str) -> AppResult<bool>;
    fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()>;
    fn list_custom_roles(&self) -> AppResult<Vec<CustomRoleConfig>>;
    fn save_custom_role(&self, role: &CustomRoleConfig) -> AppResult<CustomRoleConfig>;
    fn get_hook_approval(&self, workspace_root: &str) -> AppResult<Option<String>>;
    fn save_hook_approval(&self, workspace_root: &str, config_sha256: &str) -> AppResult<()>;
}

/// 2. Model gateway HTTP/SSE streaming & catalog port (`crates/net`).
#[async_trait]
pub trait ModelClient: Send + Sync {
    async fn stream_turn(
        &self,
        req: ModelStreamRequest<'_>,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError>;
    /// The chat model `model_id` from the live directory, or `NET-100` when the directory lacks it.
    async fn model_spec(
        &self,
        config: &GlobalConfig,
        model_id: &str,
        refresh: bool,
    ) -> AppResult<ModelSpec>;
    /// Reads the live directory again and returns every chat model it offers.
    async fn sync_gateway_models(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>>;
}

/// 4. Memory palace store port (`crates/store` / `crates/net`, Section 6.6).
#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<MemoryEntry>;
    async fn search(
        &self,
        palace_id: &str,
        query: &str,
        room: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemorySearchHit>>;
    async fn list(
        &self,
        palace_id: &str,
        room: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<MemoryEntry>>;
    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool>;
    async fn delete_auto_for_conversation(&self, conversation_id: &str) -> AppResult<usize>;
    async fn export_entries(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>>;
    async fn import_entries(&self, palace_id: &str, entries: &[MemoryEntry]) -> AppResult<usize>;
    async fn rebuild_index(&self, palace_id: &str) -> AppResult<usize>;
}

/// 5. Browser automation driver port (`crates/drivers`, Section 6.7).
#[async_trait]
pub trait BrowserDriver: Send + Sync {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError>;
    async fn allocate_space_with_profile(
        &self,
        conversation_id: Option<String>,
        profile_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError>;
    async fn is_available(&self) -> bool;
    async fn release_space(&self, space_id: &str) -> Result<bool, AppError>;
    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError>;
    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError>;
    async fn execute_compound_actions_on_page(
        &self,
        space_id: &str,
        page_label: Option<&str>,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
        capture_screenshot: bool,
    ) -> Result<BrowserExecResult, AppError>;
    async fn allocate_page(&self, space_id: &str) -> AppResult<String>;
    async fn close_page(&self, space_id: &str, page_label: &str) -> AppResult<bool>;
    async fn set_space_status(
        &self,
        space_id: &str,
        status: BrowserSpaceStatus,
    ) -> Result<(), AppError>;
    async fn list_profiles(&self) -> AppResult<Vec<BrowserProfileInfo>>;
    async fn hand_off_space(&self, space_id: &str, reason: &str) -> AppResult<BrowserHandOffInfo>;
    async fn take_over_space(&self, space_id: &str) -> AppResult<BrowserSpaceState>;
    /// Derived: finishing a space releases it unless the driver has more to tear down.
    async fn finish_space(&self, space_id: &str) -> AppResult<bool> {
        self.release_space(space_id).await
    }
    async fn pick_element(&self, space_id: &str) -> AppResult<Value>;
    async fn cancel_active(&self, space_id: &str) -> AppResult<bool>;
    async fn health_check(&self) -> Result<String, AppError>;
}

/// 6. OpenSSH command driver port (`crates/drivers`, Section 6.8).
#[async_trait]
pub trait SshDriver: Send + Sync {
    /// Closes all owned local connections after the caller has drained command futures.
    fn shutdown(&self) -> AppResult<()>;
    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>>;
    async fn check_state(&self, host: &SshHostConfig) -> AppResult<SshHostState>;
    async fn connect(&self, host: &SshHostConfig) -> AppResult<SshHostState>;
    async fn disconnect(&self, host: &SshHostConfig) -> AppResult<()>;
    async fn run_command(
        &self,
        host: &SshHostConfig,
        command: &str,
        timeout: Duration,
        cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput>;
    async fn forward_port(
        &self,
        host: &SshHostConfig,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshPortForward>;
    async fn cancel_forward(
        &self,
        host: &SshHostConfig,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<bool>;
    async fn host_key_target(&self, alias: &str) -> AppResult<(String, u16, std::path::PathBuf)>;
}

/// 9. Subsystem health probe port (implemented per crate, wired in Section 7.6).
#[async_trait]
pub trait HealthProbe: Send + Sync {
    fn name(&self) -> &'static str;
    async fn check(&self) -> AppResult<String>;
}

/// Availability of the host OS terminal sandbox (R1) and OS sandbox policy computed from RunCtx.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxAvailability {
    Available,
    Unavailable { reason: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSandboxPolicy {
    pub workspace_root: Option<std::path::PathBuf>,
    pub data_dir: Option<std::path::PathBuf>,
    pub read_only: bool,
    pub allow_network: bool,
    pub allow_unsandboxed_once: bool,
    pub hook_active: bool,
}
impl TerminalSandboxPolicy {
    pub fn for_workspace(
        workspace_root: Option<std::path::PathBuf>,
        data_dir: Option<std::path::PathBuf>,
        read_only: bool,
    ) -> Self {
        Self {
            workspace_root,
            data_dir,
            read_only,
            allow_network: true,
            allow_unsandboxed_once: false,
            hook_active: false,
        }
    }
}
/// Explicit outcome of merging a sub-run Git worktree branch back into the parent workspace (R2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WorktreeMergeOutcome {
    Merged,
    Conflict { files: Vec<String> },
    Failed { reason: String },
}

/// 10. Local project workspace, Git worktree/diff/checkpoint, managed terminal & external CLI port (`crates/drivers`, v0.4.0).
#[async_trait]
pub trait WorkspaceHost: Send + Sync {
    async fn is_git_worktree(&self, root: &str) -> AppResult<bool>;
    async fn reveal_directory(&self, directory: &str) -> AppResult<()>;
    async fn pick_native_folder(&self) -> AppResult<Option<String>>;
    async fn init_git(&self, root: &str, directory: std::fs::File) -> AppResult<()>;
    async fn inspect_workspace(
        &self,
        root_path: &str,
        worktree_path: Option<&str>,
    ) -> AppResult<WorkspaceStatus>;
    async fn create_worktree(
        &self,
        root_path: &str,
        branch_name: &str,
    ) -> AppResult<(String, String)>;
    async fn create_worktree_in(
        &self,
        root_path: &str,
        branch_name: &str,
        parent_dir: Option<&str>,
        base_ref: Option<&str>,
    ) -> AppResult<(String, String)>;
    async fn remove_worktree(
        &self,
        root_path: &str,
        worktree_path: &str,
        branch_name: Option<&str>,
    ) -> AppResult<()>;
    async fn merge_worktree_branch(
        &self,
        root_path: &str,
        branch_name: &str,
    ) -> AppResult<WorktreeMergeOutcome>;
    async fn git_diff(&self, cwd: &str) -> AppResult<String>;
    /// HEAD below `cwd`: folder entries, or `(commit, size, bytes when size <= max)` for a regular file.
    async fn list_committed_entries(
        &self,
        cwd: &str,
        rel_dir: &str,
    ) -> AppResult<Vec<crate::WorkspaceFileEntry>>;
    async fn read_committed_file(
        &self,
        cwd: &str,
        rel_path: &str,
        max_bytes: u64,
    ) -> AppResult<(String, u64, Option<Vec<u8>>)>;
    async fn structured_diff(
        &self,
        cwd: &str,
        from_ref: Option<&str>,
        to_ref: Option<&str>,
        scope: &str,
    ) -> AppResult<StructuredDiff>;
    async fn git_diff_range(
        &self,
        cwd: &str,
        base_ref: &str,
        head_ref: Option<&str>,
    ) -> AppResult<(String, Vec<String>)>;
    async fn list_worktrees_and_branches(
        &self,
        root_path: &str,
        branch_prefix: &str,
    ) -> AppResult<(Vec<String>, Vec<String>)>;
    async fn create_checkpoint(
        &self,
        conversation_id: &str,
        cwd: &str,
        label: &str,
    ) -> AppResult<GitCheckpoint>;
    async fn create_turn_checkpoint(
        &self,
        conversation_id: &str,
        cwd: &str,
        turn_idx: u32,
        label: &str,
    ) -> AppResult<GitCheckpoint>;
    async fn rollback_checkpoint(&self, cwd: &str, snapshot_ref: &str) -> AppResult<String>;
    async fn revert_file_to_checkpoint(
        &self,
        cwd: &str,
        snapshot_ref: &str,
        file_path: &str,
    ) -> AppResult<String>;
    async fn delete_conversation_checkpoints(
        &self,
        cwd: &str,
        conversation_id: &str,
    ) -> AppResult<u32>;
    async fn git_commit(&self, cwd: &str, message: &str, files: &[String]) -> AppResult<String>;
    async fn git_push(
        &self,
        cwd: &str,
        remote: Option<&str>,
        branch: Option<&str>,
    ) -> AppResult<String>;
    async fn exec_terminal(
        &self,
        req: &TerminalExecRequest,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> AppResult<TerminalExecResult>;
    fn sandbox_availability(&self) -> SandboxAvailability;
    async fn exec_terminal_with_policy(
        &self,
        req: &TerminalExecRequest,
        policy: &TerminalSandboxPolicy,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> AppResult<TerminalExecResult>;
    async fn cancel_terminal(&self, exec_id: &str) -> AppResult<bool>;
    async fn exec_pty(
        &self,
        req: &TerminalExecRequest,
        policy: &TerminalSandboxPolicy,
        size: crate::TerminalSize,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> AppResult<TerminalExecResult>;
    fn terminal_sessions(&self) -> Vec<crate::TerminalSessionInfo>;
    async fn write_terminal(&self, exec_id: &str, input: &str) -> AppResult<()>;
    fn resize_terminal(&self, exec_id: &str, size: crate::TerminalSize) -> AppResult<()>;
    fn detach_terminal(&self, exec_id: &str) -> AppResult<crate::TerminalSessionInfo>;
    fn signal_terminal(&self, exec_id: &str, signal: crate::TerminalSignal) -> AppResult<()>;
    fn shutdown_terminals(&self);
}

/// Per-origin secret-slot port implemented by `crates/store` (ADR-017). `origin` is the
/// canonical HTTPS origin, so the NOEXP gateway and every external provider never share a key.
pub trait SecretStore: Send + Sync {
    fn get_api_key_for_origin(&self, origin: &str) -> AppResult<Option<String>>;
    fn set_api_key_for_origin(&self, origin: &str, api_key: &str) -> AppResult<()>;
    fn delete_api_key_for_origin(&self, origin: &str) -> AppResult<()>;
}

/// 9. Narrow gateway credential port injected by `app` into `net::pi_gateway_proxy` (ADR-018),
/// keeping raw API keys and OAuth tokens inside Rust memory without coupling `net` to `store`.
#[async_trait]
pub trait CredentialProvider: Send + Sync {
    async fn resolve_gateway_credentials(&self) -> AppResult<GatewayCredentials>;
    /// Resolves one external provider's base URL and key by ID; NOEXP keeps its own path.
    async fn resolve_provider_credentials(
        &self,
        provider_id: &str,
    ) -> AppResult<GatewayCredentials>;
    async fn refresh_oauth_if_needed(&self) -> AppResult<bool>;
}
