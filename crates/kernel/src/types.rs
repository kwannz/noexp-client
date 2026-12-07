use crate::error::AppError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use ts_rs::TS;

pub const DEFAULT_MODEL_ID: &str = "gpt-6.1-terra";
/// The one NOEXP gateway origin of this build, fixed at compile time (GW-01, ADR-016): the
/// official build talks only to ai.noexp.net, a build with the `gray-gateway` feature only to the
/// gray gateway pro.noexp.net. There is no runtime switch; every gateway URL derives from here.
macro_rules! official_gateway_origin {
    () => {
        "https://ai.noexp.net"
    };
}
#[cfg(not(feature = "gray-gateway"))]
macro_rules! gateway_origin {
    () => {
        official_gateway_origin!()
    };
}
#[cfg(feature = "gray-gateway")]
macro_rules! gateway_origin {
    () => {
        "https://pro.noexp.net"
    };
}
pub const DEFAULT_GATEWAY_URL: &str = concat!(gateway_origin!(), "/v1");
/// This build's gateway origin; names its slot in the single keychain entry (ADR-016).
pub const GATEWAY_ORIGIN: &str = gateway_origin!();
/// The official build's origin. A key stored before per-gateway slots existed belongs to it.
pub const OFFICIAL_GATEWAY_ORIGIN: &str = official_gateway_origin!();
pub const GATEWAY_IS_GRAY: bool = cfg!(feature = "gray-gateway");
/// Application identifier naming this build's data directory and instance lock. Gray builds keep
/// their own local data so they never share a database with the official build (ADR-016); the
/// keychain service name is separate and stays the single `ai.noexp.workspace` entry.
#[cfg(not(feature = "gray-gateway"))]
pub const APP_IDENTIFIER: &str = BUILD_APP_IDENTIFIERS[0];
#[cfg(feature = "gray-gateway")]
pub const APP_IDENTIFIER: &str = BUILD_APP_IDENTIFIERS[1];
/// Every build's identifier (official, gray). Both builds can be installed side by side, so code
/// that must hide all app data (the terminal sandbox) covers each of them, not only its own.
pub const BUILD_APP_IDENTIFIERS: [&str; 2] = ["ai.noexp.workspace", "ai.noexp.workspace.gray"];
/// NOEXP's `/v1/models` entries carry no context window. NOEXP publishes 1,050,000 tokens for every
/// GPT-6 text model at https://ai.noexp.net/docs/; for any other model the window is unknown.
pub fn published_context_window(model_id: &str) -> Option<u32> {
    match model_id {
        "deepseek-chat" | "deepseek-reasoner" => Some(128_000),
        id if id.starts_with("gpt-6") => Some(1_050_000),
        _ => None,
    }
}
/// The same page publishes reasoning efforts low/medium/high/xhigh/max over `/v1/responses` for every
/// GPT-6 text model; any other model is offered only without an effort (`Default`).
pub fn published_reasoning_efforts(model_id: &str) -> Vec<ReasoningEffort> {
    if model_id.starts_with("gpt-6") {
        ReasoningEffort::ALL.to_vec()
    } else {
        vec![ReasoningEffort::Default]
    }
}

fn default_true() -> bool {
    true
}
fn default_commit_style() -> String {
    "repo_conventions".to_string()
}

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
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub total_tokens: Option<u32>,
    pub cost_usd: Option<f64>,
    /// Input tokens the gateway served from its prompt cache (part of `prompt_tokens`).
    #[serde(default)]
    pub cached_tokens: Option<u32>,
    /// Output tokens the model spent reasoning (part of `completion_tokens`).
    #[serde(default)]
    pub reasoning_tokens: Option<u32>,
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
    #[serde(default)]
    #[ts(optional = nullable)]
    pub bot_id: Option<String>,
    pub content: String,
    pub reasoning: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub reasoning_duration_ms: Option<u64>,
    pub muted_from_context: bool,
    #[serde(default)]
    pub token_count: u32,
    pub attachments: Vec<Attachment>,
    pub token_usage: Option<TokenUsage>,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, TS)]
#[ts(rename_all = "snake_case")]
pub enum PermissionMode {
    Plan,
    Collaborate,
    #[default]
    Yolo,
}
impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Collaborate => "collaborate",
            Self::Yolo => "yolo",
        }
    }
    /// The single spelling table (serde, SQLite rows, SKILL.md): canonical names plus legacy 4-tier aliases.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plan" => Some(Self::Plan),
            "collaborate" | "supervised" | "auto_edit" | "autoedit" => Some(Self::Collaborate),
            "yolo" | "auto" => Some(Self::Yolo),
            _ => None,
        }
    }
}
impl Serialize for PermissionMode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for PermissionMode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Self::parse(&raw).ok_or_else(|| {
            serde::de::Error::unknown_variant(&raw, &["plan", "collaborate", "yolo"])
        })
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    #[default]
    Default,
    Low,
    Medium,
    High,
    #[serde(rename = "xhigh")]
    #[ts(rename = "xhigh")]
    XHigh,
    Max,
}

impl ReasoningEffort {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::XHigh,
        Self::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// Thinking is on exactly when an effort other than `Default` applies.
    pub fn is_thinking(self) -> bool {
        self != Self::Default
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum GatewayTransport {
    #[default]
    Websocket,
    Http,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub active_model: String,
    pub skill_id: Option<String>,
    pub root_message_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub parent_conversation_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub fork_message_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub context_end_message_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub workspace_owner_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub browser_profile_id: Option<String>,
    #[serde(default)]
    pub browser_control_state: BrowserControlState,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub browser_space_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub permission_mode: PermissionMode,
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub workspace_root: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub worktree_branch: Option<String>,
    /// The SSH server this conversation works on; `None` is the local machine.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub ssh_profile_id: Option<String>,
    /// Number of group bots attached to this conversation (`> 0` marks an Orca-style group room).
    #[serde(default)]
    pub group_bot_count: u32,
    pub created_at: String,
    pub updated_at: String,
}

/// One chat model from the live NOEXP directory. Advertised capabilities take precedence;
/// only absent capability fields may use the legacy published metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    pub provider: String,
    #[serde(default = "crate::providers::default_provider_id")]
    pub provider_id: String,
    pub context_window: Option<u32>,
    #[serde(default)]
    pub kind: crate::ModelKind,
    #[serde(default)]
    pub is_estimated: bool,
    #[serde(default)]
    pub supported_efforts: Vec<ReasoningEffort>,
    #[serde(default)]
    pub default_effort: Option<ReasoningEffort>,
    #[serde(default)]
    pub unsupported_efforts: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SkillCategory {
    #[default]
    General,
    Research,
    Development,
    Operations,
    Analysis,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    pub system_prompt: String,
    pub enabled_tools: Vec<String>,
    pub default_model: String,
    #[serde(default)]
    pub category: SkillCategory,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub recommended_role: Option<String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub checklist: Vec<String>,
    #[serde(default)]
    pub usage_count: u32,
    #[serde(default)]
    pub updated_at: String,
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
    pub gateway_transport: GatewayTransport,
    #[serde(default)]
    pub gateway_migration_notice: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub api_key_hint: Option<String>,
    #[serde(default)]
    pub keychain_degraded: bool,
    pub global_user_rules: String,
    pub default_model: String,
    pub max_self_heal_retries: u32,
    #[serde(default)]
    pub default_permission_mode: PermissionMode,
    #[serde(default)]
    pub command_allow_prefixes: Vec<String>,
    #[serde(default)]
    pub command_deny_prefixes: Vec<String>,
    #[serde(default)]
    pub strict_grounding: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub auxiliary_model: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub commit_model: Option<String>,
    #[serde(default)]
    pub default_reasoning_effort: ReasoningEffort,
    #[serde(default = "default_commit_style")]
    pub commit_style: String,
    #[serde(default)]
    pub compaction: crate::CompactionSettings,
    #[serde(default)]
    pub providers: Vec<crate::providers::ModelProviderConfig>,
    /// Read-only: whether this build talks to the gray gateway. Always set from `GATEWAY_IS_GRAY`.
    #[serde(default, skip_deserializing)]
    pub gateway_gray: bool,
}
impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            gateway_base_url: DEFAULT_GATEWAY_URL.to_string(),
            api_key: String::new(),
            has_api_key: false,
            gateway_transport: GatewayTransport::default(),
            gateway_migration_notice: false,
            api_key_hint: None,
            keychain_degraded: false,
            global_user_rules: String::new(),
            default_model: DEFAULT_MODEL_ID.to_string(),
            max_self_heal_retries: 2,
            default_permission_mode: PermissionMode::Yolo,
            command_allow_prefixes: Vec::new(),
            command_deny_prefixes: Vec::new(),
            strict_grounding: false,
            auxiliary_model: Some(DEFAULT_MODEL_ID.into()),
            commit_model: Some(DEFAULT_MODEL_ID.into()),
            default_reasoning_effort: ReasoningEffort::Default,
            commit_style: default_commit_style(),
            compaction: crate::CompactionSettings::default(),
            providers: Vec::new(),
            gateway_gray: GATEWAY_IS_GRAY,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TokenBudget {
    pub system_protocol_tokens: u32,
    pub global_rules_tokens: u32,
    #[serde(alias = "presetTokens")]
    pub skill_tokens: u32,
    pub history_tokens: u32,
    pub muted_saved_tokens: u32,
    #[serde(default)]
    pub compacted_saved_tokens: u32,
    #[serde(default)]
    pub active_compactions_count: u32,
    pub summary_tokens: u32,
    #[serde(default)]
    #[ts(type = "number")]
    pub rag_tokens: usize,
    #[serde(default, alias = "offloadedRefsCount")]
    #[ts(type = "number")]
    pub stored_outputs_count: usize,
    pub total_context_tokens: u32,
    pub context_window: u32,
    pub utilization_pct: f64,
    /// Context size the gateway reported for the last reply still valid for this context
    /// (CTX-ACCT-01); `None` when the total is an estimate of the whole path.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub reported_context_tokens: Option<u32>,
    /// Estimate of the messages after that reply; 0 when nothing was reported.
    #[serde(default)]
    pub trailing_estimate_tokens: u32,
    #[serde(default)]
    pub window_is_estimated: bool,
    /// Prompt cache figures of the conversation's last recorded request (CTX-CACHE-01); `None`
    /// when none was recorded. Only the stored budget reads them.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub last_request_cache: Option<crate::events::LastRequestCache>,
    /// Unrestored compaction segments folded into a later summary in this context (CTX-SUM-01).
    #[serde(default)]
    pub superseded_compaction_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CompactionLevel {
    Summary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompactionSegment {
    pub id: String,
    pub conversation_id: String,
    pub level: CompactionLevel,
    pub start_message_id: String,
    pub end_message_id: String,
    pub message_count: u32,
    pub original_tokens: u32,
    pub compacted_tokens: u32,
    pub saved_tokens: u32,
    pub summary_text: String,
    #[serde(default)]
    pub restored: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedRunInfo {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub last_tool_name: Option<String>,
    #[serde(default)]
    pub had_in_progress_tool: bool,
    pub interrupted_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StoredChatDraft {
    pub text: String,
    pub revision: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTreeView {
    #[serde(default)]
    pub draft: StoredChatDraft,
    pub conversation: Conversation,
    #[ts(type = "Record<string, MessageNode>")]
    pub nodes: HashMap<String, MessageNode>,
    pub active_path: Vec<MessageNode>,
    pub budget: TokenBudget,
    #[serde(default)]
    pub interrupted_runs: Vec<InterruptedRunInfo>,
}

// --- Run Lifecycle & Ask Contracts ---
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Idle,
    CompilingPrompt,
    Streaming,
    ExecutingTool,
    AwaitingApproval,
    SelfHealing,
    Completed,
    Cancelled,
    Failed,
    Interrupted,
}
impl RunPhase {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::Failed | Self::Interrupted
        )
    }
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
    ComputerControl,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    #[default]
    GuardAction,
    SiteAccess,
    EnableCapability,
    TrustHost,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RuleLayer {
    Fixed,
    Default,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum AskDecision {
    ApproveOnce,
    ApproveForRun,
    ApproveForConversation,
    AllowSessionPrefix {
        prefix: String,
    },
    Deny {
        #[serde(default)]
        #[ts(optional = nullable)]
        note: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AskRequest {
    pub request_id: String,
    pub conversation_id: String,
    pub space_id: Option<String>,
    #[serde(default)]
    pub kind: AskKind,
    pub category: RiskCategory,
    pub summary: String,
    #[serde(default)]
    pub why_asked: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub rule_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub rule_layer: Option<RuleLayer>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub matched_snippet: Option<String>,
    #[serde(default)]
    pub merged_items: Vec<String>,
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
    Screenshot,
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
    #[serde(default)]
    #[ts(optional = nullable)]
    pub notice: Option<String>,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DirectDelegation {
    pub role_id: String,
    pub task: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct SendMessageRequest {
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub content: String,
    pub model: Option<String>,
    pub skill_id: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub enable_thinking: bool,
    #[serde(default)]
    pub enable_browser: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default)]
    pub direct_delegations: Vec<DirectDelegation>,
    #[serde(default)]
    pub preload_skills: Vec<String>,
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
    #[serde(default)]
    #[ts(optional = nullable)]
    pub reasoning_effort: Option<ReasoningEffort>,
}

// --- Stage 5 Contracts: 6.4 Capabilities, 6.6 Memory Palace, 6.7 Browser ---
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityKind {
    Browser,
    Ssh,
    Computer,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationCapability {
    pub conversation_id: String,
    pub capability: CapabilityKind,
    pub granted_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BrowserControlState {
    #[default]
    Idle,
    Agent,
    HandedOff,
    User,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProfileInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SitePermission {
    pub conversation_id: String,
    pub origin: String,
    pub granted_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BrowserHandOffInfo {
    pub space_id: String,
    pub reason: String,
    pub url: String,
    pub instructions: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryBackendKind {
    #[default]
    EmbeddedSqlite,
    Qdrant,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PalaceConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub backend: MemoryBackendKind,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub external_url: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub external_api_key: Option<String>,
    #[serde(default)]
    pub has_external_api_key: bool,
    pub chunk_size: u32,
    pub chunk_overlap: u32,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    AutoDistill,
    #[default]
    ExplicitUser,
    ExplicitModel,
    ToolArtifact,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub id: String,
    pub palace_id: String,
    pub room: String,
    pub content: String,
    #[serde(default)]
    pub source: MemorySource,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub message_id: Option<String>,
    pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MemorySearchHit {
    pub entry: MemoryEntry,
    #[serde(default)]
    pub score: f32,
    #[ts(type = "number")]
    pub tokens: usize,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationPalaceMount {
    pub conversation_id: String,
    pub palace_id: String,
    pub mounted_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StoredOutput {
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
pub enum SshHostState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    DirectAvailable,
    Reconnecting,
    Failed,
    Stopped,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshPortForward {
    pub local_port: u16,
    pub remote_port: u16,
    pub requested_local_port: u16,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub notice: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshHostConfig {
    pub id: String,
    pub alias: String,
    pub label: String,
    #[serde(default = "default_true")]
    pub read_only_mode: bool,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub remote_dir: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshHostSummary {
    pub id: String,
    pub alias: String,
    pub label: String,
    pub read_only_mode: bool,
    pub state: SshHostState,
    pub last_error: Option<String>,
    pub updated_at: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub remote_dir: Option<String>,
    #[serde(default)]
    pub forwards: Vec<SshPortForward>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub reconnect_attempt: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub reconnect_since: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigAlias {
    pub alias: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SshExecRequest {
    pub conversation_id: Option<String>,
    pub profile_id: String,
    pub command: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub exec_id: Option<String>,
}

// --- Stage 7 Contracts: 6.9 MCP Plugins, 6.10 Rules/Roles, 7.3 Telemetry, 7.6 Diagnose ---
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PluginStatus {
    #[default]
    ManifestPending,
    ToolsPending,
    Enabled,
    Disabled,
    Tampered,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub entry_path: String,
    #[serde(default)]
    pub env_allowlist: Vec<String>,
    #[serde(default)]
    pub manifest_hash: String,
    #[serde(default)]
    pub entry_hash: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PluginToolInfo {
    pub plugin_id: String,
    pub name: String,
    pub description: String,
    #[ts(type = "Record<string, unknown>")]
    pub input_schema: Value,
    #[serde(default)]
    pub auto_approve: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PluginRecord {
    pub manifest: PluginManifest,
    pub status: PluginStatus,
    #[serde(default)]
    pub tools: Vec<PluginToolInfo>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}
/// Compiler-enforced user rule action (Section 6.10): NO `Allow` variant exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UserRuleAction {
    Ask,
    Deny,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UserGuardRule {
    pub id: String,
    pub name: String,
    pub target: String,
    pub pattern: String,
    pub action: UserRuleAction,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GuardRuleException {
    pub id: String,
    pub rule_id: String,
    pub scope: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CustomRoleConfig {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub allowed_tools: Vec<String>,
    pub max_tool_steps: u32,
    #[ts(type = "number")]
    pub max_duration_secs: u64,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum HealthCheckStatus {
    Ok,
    Warn,
    Error,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckItem {
    pub subsystem: String,
    pub status: HealthCheckStatus,
    pub message: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
}

// --- Goal v0.3.0 Contracts: Feedback, Monitor, Schedules, Todos, Tasks, Code Metrics, Versions ---
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackStatus {
    #[default]
    Open,
    Triaged,
    Resolved,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScheduleTrigger {
    Interval {
        secs: u32,
    },
    Cron {
        expr: String,
    },
    Once {
        #[serde(rename = "runAt")]
        run_at: String,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleJob {
    pub id: String,
    pub name: String,
    pub prompt: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub skill_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub role_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub model: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub timeout_secs: Option<u32>,
    pub trigger: ScheduleTrigger,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub next_run_at: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub run_count: u32,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TodoPriority {
    Low,
    #[default]
    Medium,
    High,
    Urgent,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub priority: TodoPriority,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub due_at: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub linked_task_id: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum WorkTaskStatus {
    #[default]
    Todo,
    InProgress,
    Review,
    Done,
    Blocked,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkTaskItem {
    pub id: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub parent_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: WorkTaskStatus,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub assigned_role: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub linked_run_id: Option<String>,
    #[serde(default)]
    pub progress_pct: u8,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

// --- Round 3 v0.4.0 Contracts: Workspace/Git/CLI, Managed Terminal, Plan-First Workflow, Background Tasks ---
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitCheckpoint {
    pub id: String,
    pub conversation_id: String,
    pub label: String,
    pub snapshot_ref: String,
    pub files_changed: u32,
    pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceStatus {
    pub root_path: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub branch: Option<String>,
    pub is_git_repo: bool,
    pub dirty_count: u32,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub context_files: Vec<String>,
    #[serde(default)]
    pub checkpoints: Vec<GitCheckpoint>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalExecRequest {
    #[serde(default)]
    #[ts(optional = nullable)]
    pub exec_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub cwd: Option<String>,
    pub command: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub timeout_secs: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalExecResult {
    pub exec_id: String,
    pub cwd: String,
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    #[serde(default, alias = "offloadedRefId")]
    #[ts(optional = nullable)]
    pub stored_output_id: Option<String>,
    pub duration_ms: u32,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStage {
    #[default]
    Plan,
    AwaitingApproval,
    Execute,
    Dispatched,
    Verify,
    Completed,
    Cancelled,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowPlanStep {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub risk: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub evidence: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowState {
    pub conversation_id: String,
    #[serde(default)]
    pub stage: WorkflowStage,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub steps: Vec<WorkflowPlanStep>,
    #[serde(default)]
    pub verification: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub grounding_warnings: Vec<String>,
    #[serde(default)]
    pub read_files: Vec<String>,
    #[serde(default)]
    pub verified_commands: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskKind {
    AgentRun,
    SubAgent,
    Schedule,
    Terminal,
    Ssh,
    Plugin,
    Workflow,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskStatus {
    Queued,
    Running,
    AwaitingApproval,
    Completed,
    Cancelled,
    Failed,
    MayStillBeRunning,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTaskInfo {
    pub task_id: String,
    pub kind: BackgroundTaskKind,
    pub title: String,
    pub status: BackgroundTaskStatus,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub progress_pct: Option<u8>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub stage: Option<String>,
    #[serde(default)]
    pub log_summary: String,
    pub started_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub cancellable: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: String,
    #[ts(optional = nullable)]
    pub old_line: Option<u32>,
    #[ts(optional = nullable)]
    pub new_line: Option<u32>,
    pub text: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<DiffHunk>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StructuredDiff {
    pub scope: String,
    pub is_git_repo: bool,
    #[ts(optional = nullable)]
    pub base_ref: Option<String>,
    #[ts(optional = nullable)]
    pub head_ref: Option<String>,
    #[ts(optional = nullable)]
    pub notice: Option<String>,
    pub files: Vec<DiffFile>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FanoutBranchSummary {
    pub branch_id: String,
    pub model_id: String,
    pub branch_name: String,
    pub worktree_path: String,
    pub status: String,
    pub reply: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub error: Option<String>,
    #[serde(default)]
    pub verification_status: String,
    #[serde(default)]
    pub diff: String,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub prompt_tokens: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub completion_tokens: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub total_tokens: Option<u32>,
    #[serde(default)]
    #[ts(type = "number")]
    pub duration_ms: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FanoutSessionView {
    pub session_id: String,
    pub conversation_id: String,
    pub workspace_root: String,
    pub prompt: String,
    pub base_checkpoint_id: String,
    pub base_sha: String,
    pub status: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub merged_branch_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub pre_merge_checkpoint_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub merge_outcome: Option<crate::ports::WorktreeMergeOutcome>,
    #[serde(default)]
    pub branches: Vec<FanoutBranchSummary>,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum QueuedMessageStatus {
    #[default]
    Pending,
    AwaitingConfirmation,
    Dispatched,
    Completed,
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: String,
    pub conversation_id: String,
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub status: QueuedMessageStatus,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub dispatched_run_id: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MessageQueueSnapshot {
    pub conversation_id: String,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub pause_reason: Option<String>,
    #[serde(default)]
    pub items: Vec<QueuedMessage>,
}
