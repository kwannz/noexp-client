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
    pub api_key: String,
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

pub fn default_models() -> Vec<ModelSpec> {
    vec![
        ModelSpec {
            id: "claude-sonnet-4".to_string(),
            name: "Claude Sonnet 4".to_string(),
            provider: "claude".to_string(),
            tags: vec![
                "Reasoning".to_string(),
                "Vision".to_string(),
                "Tools".to_string(),
                "Code".to_string(),
            ],
            billing_multiplier: 1.0,
            context_window: 200_000,
            input_price_per_1k: 0.003,
            output_price_per_1k: 0.015,
        },
        ModelSpec {
            id: "gpt-4.1".to_string(),
            name: "GPT-4.1".to_string(),
            provider: "openai".to_string(),
            tags: vec![
                "Vision".to_string(),
                "Tools".to_string(),
                "Fast".to_string(),
            ],
            billing_multiplier: 1.0,
            context_window: 128_000,
            input_price_per_1k: 0.002,
            output_price_per_1k: 0.008,
        },
        ModelSpec {
            id: "o3-mini".to_string(),
            name: "o3-mini".to_string(),
            provider: "openai".to_string(),
            tags: vec!["Reasoning".to_string(), "Fast".to_string()],
            billing_multiplier: 0.6,
            context_window: 200_000,
            input_price_per_1k: 0.0011,
            output_price_per_1k: 0.0044,
        },
        ModelSpec {
            id: "deepseek-r1".to_string(),
            name: "DeepSeek R1".to_string(),
            provider: "openai".to_string(),
            tags: vec!["Reasoning".to_string(), "Code".to_string()],
            billing_multiplier: 0.3,
            context_window: 128_000,
            input_price_per_1k: 0.00055,
            output_price_per_1k: 0.00219,
        },
        ModelSpec {
            id: "gemini-2.5-pro".to_string(),
            name: "Gemini 2.5 Pro".to_string(),
            provider: "openai".to_string(),
            tags: vec![
                "Reasoning".to_string(),
                "Vision".to_string(),
                "Tools".to_string(),
            ],
            billing_multiplier: 1.2,
            context_window: 1_000_000,
            input_price_per_1k: 0.00125,
            output_price_per_1k: 0.01,
        },
    ]
}

pub fn find_model(model_id: &str) -> Option<ModelSpec> {
    default_models().into_iter().find(|m| m.id == model_id)
}

pub fn default_presets() -> Vec<ScenarioPreset> {
    vec![
        ScenarioPreset {
            id: "code-review".to_string(),
            title: "Code Review".to_string(),
            subtitle: "Audit diffs for correctness, safety & performance".to_string(),
            icon: "code".to_string(),
            system_prompt: "You are a principal software engineer performing a rigorous code review. \
Prioritize correctness bugs, race conditions, security flaws, and maintainability issues. \
Cite concrete lines and provide minimal, idiomatic fixes."
                .to_string(),
            enabled_tools: vec![],
            default_model: "claude-sonnet-4".to_string(),
        },
        ScenarioPreset {
            id: "academic-translation".to_string(),
            title: "Academic Translation".to_string(),
            subtitle: "Faithful bilingual scholarly prose & terminology".to_string(),
            icon: "languages".to_string(),
            system_prompt: "You are an expert academic translator. Preserve technical terminology, \
logical precision, and scholarly register across Chinese and English. Highlight any ambiguous \
domain terms concisely after the translation."
                .to_string(),
            enabled_tools: vec![],
            default_model: "gpt-4.1".to_string(),
        },
        ScenarioPreset {
            id: "architecture-design".to_string(),
            title: "Architecture Design".to_string(),
            subtitle: "System boundaries, trade-offs & failure modes".to_string(),
            icon: "layers".to_string(),
            system_prompt: "You are a staff systems architect. Design minimal, high-cohesion architectures. \
State explicit trade-offs, data contracts, concurrency invariants, and failure recovery paths. \
Avoid speculative over-abstraction."
                .to_string(),
            enabled_tools: vec![],
            default_model: "o3-mini".to_string(),
        },
        ScenarioPreset {
            id: "browser-research".to_string(),
            title: "Browser Research".to_string(),
            subtitle: "Live web inspection with ego lite Spaces & HITL guardrails".to_string(),
            icon: "globe".to_string(),
            system_prompt: "You are a web research agent operating isolated ego lite browser Spaces. \
Batch navigation, wait, and semantic snapshot steps into concise compound actions, cite verified URLs, \
and pause for human approval before any payment, account mutation, submission, or CAPTCHA."
                .to_string(),
            enabled_tools: vec!["ego_lite_browser".to_string()],
            default_model: "claude-sonnet-4".to_string(),
        },
    ]
}
