use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::AppError;

pub const DEFAULT_MODEL_ID: &str = "claude-sonnet-4";
pub const DEFAULT_GATEWAY_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_CONTEXT_WINDOW: u32 = 200_000;
pub const DEFAULT_SYSTEM_PROTOCOL: &str = "You are Prism AI Workspace, a precise, helpful AI assistant. \
Follow user instructions carefully, respect context constraints, keep responses clear and well-structured, \
and use fenced code blocks with explicit language tags when outputting code or previewable artifacts.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    System,
    User,
    Assistant,
    Tool,
}

impl MessageRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "system" => Ok(Self::System),
            "user" => Ok(Self::User),
            "assistant" => Ok(Self::Assistant),
            "tool" => Ok(Self::Tool),
            other => Err(AppError::Storage(format!("Unknown message role: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub mime_type: String,
    pub data_url_or_path: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MessageNode {
    pub id: String,
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub children_ids: Vec<String>,
    pub active_child_id: Option<String>,
    pub role: MessageRole,
    pub model: Option<String>,
    pub content: String,
    pub reasoning: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub reasoning_duration_ms: Option<u64>,
    pub muted_from_context: bool,
    pub attachments: Vec<Attachment>,
    pub token_usage: Option<TokenUsage>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub active_model: String,
    pub preset_id: Option<String>,
    pub root_message_id: Option<String>,
    pub rolling_summary: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub tags: Vec<String>,
    pub billing_multiplier: f64,
    pub context_window: u32,
    pub input_price_per_1k: f64,
    pub output_price_per_1k: f64,
    #[serde(default)]
    pub is_estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioPreset {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    pub system_prompt: String,
    pub enabled_tools: Vec<String>,
    pub default_model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GlobalConfig {
    pub gateway_base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub has_api_key: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub api_key_hint: Option<String>,
    #[serde(default)]
    pub keychain_degraded: bool,
    pub global_user_rules: String,
    pub balance_usd: f64,
    pub default_model: String,
    pub max_self_heal_retries: u32,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            gateway_base_url: DEFAULT_GATEWAY_URL.to_string(),
            api_key: String::new(),
            has_api_key: false,
            api_key_hint: None,
            keychain_degraded: false,
            global_user_rules: String::new(),
            balance_usd: 0.0,
            default_model: DEFAULT_MODEL_ID.to_string(),
            max_self_heal_retries: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TokenBudget {
    pub system_protocol_tokens: u32,
    pub global_rules_tokens: u32,
    pub preset_tokens: u32,
    pub history_tokens: u32,
    pub muted_saved_tokens: u32,
    pub summary_tokens: u32,
    #[serde(default)]
    #[ts(type = "number")]
    pub rag_tokens: usize,
    #[serde(default)]
    #[ts(type = "number")]
    pub offloaded_refs_count: usize,
    pub total_context_tokens: u32,
    pub context_window: u32,
    pub utilization_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTreeView {
    pub conversation: Conversation,
    #[ts(type = "Record<string, MessageNode>")]
    pub nodes: HashMap<String, MessageNode>,
    pub active_path: Vec<MessageNode>,
    pub budget: TokenBudget,
}

// --- Sprint 2 & Sprint 3 shared DTOs ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum HarnessPhase {
    Idle,
    CompilingPrompt,
    Streaming,
    ExecutingTool,
    AwaitingApproval,
    SelfHealing,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RiskCategory {
    Payment,
    SendCommunication,
    DeleteData,
    #[serde(rename = "captcha_or_2fa")]
    CaptchaOr2fa,
    ExternalSubmit,
    HighRiskSsh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub request_id: String,
    pub conversation_id: String,
    pub space_id: Option<String>,
    pub category: RiskCategory,
    pub summary: String,
    pub target_url: Option<String>,
    pub actions_preview: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BrowserAction {
    Navigate {
        url: String,
    },
    Wait {
        #[ts(optional = nullable)]
        selector: Option<String>,
        #[ts(optional = nullable, type = "number | null")]
        ms: Option<u64>,
    },
    Fill {
        selector: String,
        value: String,
    },
    Click {
        selector: String,
    },
    Snapshot {
        #[serde(alias = "maxChars")]
        #[ts(optional = nullable, type = "number | null")]
        max_chars: Option<usize>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BrowserSpaceStatus {
    Idle,
    Busy,
    AwaitingApproval,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSpaceState {
    pub space_id: String,
    pub conversation_id: Option<String>,
    pub url: String,
    pub title: String,
    pub status: BrowserSpaceStatus,
    pub last_snapshot_summary: Option<String>,
    pub screenshot_base64: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BrowserExecResult {
    pub space_id: String,
    pub url: String,
    pub title: String,
    pub semantic_snapshot: String,
    pub screenshot_base64: Option<String>,
    pub cleaned_up: bool,
    pub step_logs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BrowserExecRequest {
    pub conversation_id: Option<String>,
    pub space_id: String,
    pub actions: Vec<BrowserAction>,
    #[serde(default)]
    pub task_done_cleanup: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageRequest {
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub content: String,
    pub model: Option<String>,
    pub preset_id: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub enable_thinking: bool,
    #[serde(default)]
    pub enable_browser: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RetryMessageRequest {
    pub conversation_id: String,
    pub target_assistant_id: String,
    pub model: String,
    #[serde(default)]
    pub enable_thinking: bool,
    #[serde(default)]
    pub enable_browser: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunStartedResponse {
    pub run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub user_message_id: Option<String>,
    pub assistant_message_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EnhancePromptResponse {
    pub enhanced_prompt: String,
    pub used_gateway: bool,
}

// --- Integration Sprint: RAG, Offload Store & SSH Channel DTOs ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RagDoc {
    pub id: String,
    pub source: String,
    pub content: String,
    #[ts(type = "number")]
    pub tokens: usize,
    #[serde(default)]
    pub score: f32,
    #[serde(default)]
    pub vec: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OffloadedRef {
    pub ref_id: String,
    pub source: String,
    pub preview: String,
    pub content: String,
    #[ts(type = "number")]
    pub total_chars: usize,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SshStatus {
    #[default]
    Disconnected,
    Connected,
    Readonly,
    Error,
}

impl SshStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disconnected => "disconnected",
            Self::Connected => "connected",
            Self::Readonly => "readonly",
            Self::Error => "error",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "disconnected" => Ok(Self::Disconnected),
            "connected" => Ok(Self::Connected),
            "readonly" => Ok(Self::Readonly),
            "error" => Ok(Self::Error),
            other => Err(AppError::Storage(format!("Unknown SSH status: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshProfile {
    pub id: String,
    pub label: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub identity_file: Option<String>,
    #[serde(default)]
    pub read_only_mode: bool,
    #[serde(default)]
    pub status: SshStatus,
    pub last_error: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshExecRequest {
    pub conversation_id: Option<String>,
    pub profile_id: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshExecResult {
    pub profile_id: String,
    pub host: String,
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub offloaded_ref_id: Option<String>,
    #[ts(type = "number")]
    pub duration_ms: u64,
}
