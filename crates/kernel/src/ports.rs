use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

use crate::error::{AppError, AppResult};
use crate::events::{
    ModelStreamRequest, SshRawOutput, StreamAttemptError, StreamAttemptOutput,
};
use crate::types::{
    Attachment, BrowserAction, BrowserExecResult, BrowserSpaceState, BrowserSpaceStatus,
    Conversation, ConversationTreeView, GlobalConfig, MessageNode, MessageRole, ModelSpec,
    OffloadedRef, ScenarioPreset, SshProfile, SshStatus, TokenBudget, TokenUsage,
};

/// 1. Persistent storage & message tree port (`crates/store`).
pub trait Store: Send + Sync {
    fn get_config(&self) -> AppResult<GlobalConfig>;
    fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig>;
    fn deduct_balance(&self, amount_usd: f64) -> AppResult<f64>;

    fn list_presets(&self) -> AppResult<Vec<ScenarioPreset>>;
    fn get_preset(&self, preset_id: &str) -> AppResult<Option<ScenarioPreset>>;

    fn create_conversation(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
    ) -> AppResult<Conversation>;
    fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>>;
    fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation>;
    fn update_conversation_meta(
        &self,
        conversation_id: &str,
        title: Option<&str>,
        active_model: Option<&str>,
        preset_id: Option<Option<&str>>,
        rolling_summary: Option<Option<&str>>,
    ) -> AppResult<Conversation>;
    fn rename_conversation(&self, conversation_id: &str, title: &str) -> AppResult<Conversation>;
    fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation>;
    fn update_conversation_preset(
        &self,
        conversation_id: &str,
        preset_id: Option<&str>,
    ) -> AppResult<Conversation>;
    fn update_conversation_rolling_summary(
        &self,
        conversation_id: &str,
        summary: Option<&str>,
    ) -> AppResult<Conversation>;
    fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool>;

    fn insert_message_node(&self, node: &MessageNode) -> AppResult<MessageNode>;
    fn update_message_content_and_usage(
        &self,
        message_id: &str,
        content: &str,
        reasoning: Option<&str>,
        token_usage: Option<&TokenUsage>,
    ) -> AppResult<MessageNode>;
    fn update_message_reasoning_duration(
        &self,
        message_id: &str,
        duration_ms: Option<u64>,
    ) -> AppResult<MessageNode>;
    fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode>;
    fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>>;
    fn set_active_child(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<()>;
    fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<MessageNode>;

    // Message tree operations
    fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView>;
    fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>>;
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
    fn switch_branch(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<ConversationTreeView>;
    fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: &str,
    ) -> AppResult<Conversation>;
    fn set_message_muted_and_budget(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<TokenBudget>;
    fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget>;
    fn compact_conversation(&self, conversation_id: &str) -> AppResult<ConversationTreeView>;

    // Offloaded refs & SSH profiles
    fn save_offloaded_ref(&self, entry: &OffloadedRef) -> AppResult<OffloadedRef>;
    fn get_offloaded_ref(&self, ref_id: &str) -> AppResult<OffloadedRef>;
    fn count_offloaded_refs(&self) -> AppResult<usize>;

    fn list_ssh_profiles(&self) -> AppResult<Vec<SshProfile>>;
    fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshProfile>;
    fn save_ssh_profile(&self, profile: &SshProfile) -> AppResult<SshProfile>;
    fn update_ssh_profile_status(
        &self,
        profile_id: &str,
        status: SshStatus,
        read_only_mode: Option<bool>,
        last_error: Option<&str>,
    ) -> AppResult<SshProfile>;
    fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool>;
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

    async fn sync_gateway_models(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>>;

    async fn enhance_prompt(
        &self,
        config: &GlobalConfig,
        raw_prompt: &str,
        preset: Option<&ScenarioPreset>,
    ) -> AppResult<Option<String>>;

    fn synthesize_model_spec(&self, model_id: &str) -> ModelSpec;
}

/// 3. Embedding port (`crates/net`, activated in Stage 5).
#[async_trait]
pub trait Embedder: Send + Sync {
    async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>>;
}

/// 4. Memory palace store port (`crates/store`, activated in Stage 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub id: String,
    pub room: String,
    pub content: String,
    pub source_conversation_id: Option<String>,
    pub created_at: String,
}

#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn save(&self, entry: &MemoryEntry) -> AppResult<()>;
    async fn search(&self, query: &str, room: Option<&str>, limit: usize) -> AppResult<Vec<MemoryEntry>>;
    async fn delete(&self, id: &str) -> AppResult<bool>;
}

/// 5. Browser automation driver port (`crates/drivers`).
#[async_trait]
pub trait BrowserDriver: Send + Sync {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError>;

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError>;

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError>;

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError>;

    async fn set_space_status(
        &self,
        _space_id: &str,
        _status: BrowserSpaceStatus,
    ) -> Result<(), AppError> {
        Ok(())
    }

    async fn health_check(&self) -> Result<String, AppError> {
        Ok("browser driver ready".to_string())
    }
}

/// 6. OpenSSH command driver port (`crates/drivers`).
#[async_trait]
pub trait SshDriver: Send + Sync {
    async fn test_connection(&self, profile: &SshProfile) -> AppResult<()>;

    async fn run_command(
        &self,
        profile: &SshProfile,
        command: &str,
        timeout: Duration,
    ) -> AppResult<SshRawOutput>;
}

/// 7. MCP plugin host port (`crates/drivers`, activated in Stage 7).
#[async_trait]
pub trait PluginHost: Send + Sync {
    async fn call_tool(&self, plugin_id: &str, tool_name: &str, args: Value) -> AppResult<Value>;
}

/// 8. Structured log sink port (`crates/app`, `crates/net`, activated in Stage 3).
pub trait LogSink: Send + Sync {
    fn write_record(&self, level: &str, module: &str, message: &str);
}

/// 9. Subsystem health probe port (implemented per crate, wired in Stage 3/7).
#[async_trait]
pub trait HealthProbe: Send + Sync {
    fn name(&self) -> &'static str;
    async fn check(&self) -> AppResult<String>;
}
