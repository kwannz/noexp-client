use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use crate::error::AppError;

pub const DEFAULT_MODEL_ID: &str = "gpt-6.1-terra";
pub const DEFAULT_GATEWAY_URL: &str = "https://ai.noexp.net/v1";
pub const DEFAULT_CONTEXT_WINDOW: u32 = 200_000;
pub const DEFAULT_SYSTEM_PROTOCOL: &str = "You are noexp, a precise, helpful AI assistant. \
Follow user instructions carefully, respect context constraints, keep responses clear and well-structured, \
and use fenced code blocks with explicit language tags when outputting code or previewable artifacts.";

fn default_true() -> bool { true }
fn default_calibration_factor() -> f64 { 1.0 }
fn default_commit_style() -> String { "repo_conventions".to_string() }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "lowercase")]
pub enum MessageRole { System, User, Assistant, Tool }
impl MessageRole {
    pub fn as_str(self) -> &'static str {
        match self { Self::System => "system", Self::User => "user", Self::Assistant => "assistant", Self::Tool => "tool" }
    }
    pub fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "system" => Ok(Self::System), "user" => Ok(Self::User),
            "assistant" => Ok(Self::Assistant), "tool" => Ok(Self::Tool),
            other => Err(AppError::Storage(format!("Unknown message role: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String, pub kind: String, pub name: String, pub mime_type: String,
    pub data_url_or_path: String, #[ts(type = "number")] pub size_bytes: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct TokenUsage { pub prompt_tokens: Option<u32>, pub completion_tokens: Option<u32>, pub total_tokens: Option<u32>, pub cost_usd: Option<f64> }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct MessageNode {
    pub id: String, pub conversation_id: String, pub parent_id: Option<String>,
    pub children_ids: Vec<String>, pub active_child_id: Option<String>,
    pub role: MessageRole, pub model: Option<String>, pub content: String, pub reasoning: Option<String>,
    #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub reasoning_duration_ms: Option<u64>,
    pub muted_from_context: bool, #[serde(default)] pub token_count: u32,
    pub attachments: Vec<Attachment>, pub token_usage: Option<TokenUsage>, pub created_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, TS)] #[ts(rename_all = "snake_case")]
pub enum PermissionMode { Plan, #[default] Collaborate, Yolo }
impl PermissionMode {
    pub fn as_str(self) -> &'static str { match self { Self::Plan => "plan", Self::Collaborate => "collaborate", Self::Yolo => "yolo" } }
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
impl Serialize for PermissionMode { fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(self.as_str()) } }
impl<'de> Deserialize<'de> for PermissionMode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Self::parse(&raw).ok_or_else(|| serde::de::Error::unknown_variant(&raw, &["plan", "collaborate", "yolo"]))
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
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
    pub fn is_thinking(self) -> bool { self != Self::Default }

    /// The effort a bare thinking switch implies when no effort was chosen.
    pub fn for_thinking(enabled: bool) -> Self { if enabled { Self::Medium } else { Self::Default } }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all="lowercase")]
pub enum GatewayTransport { #[default] Websocket, Http }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String, pub title: String, pub active_model: String,
    #[serde(alias = "presetId")] pub skill_id: Option<String>,
    pub root_message_id: Option<String>, pub rolling_summary: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub parent_conversation_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub fork_message_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub context_end_message_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub workspace_owner_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub browser_profile_id: Option<String>,
    #[serde(default)] pub browser_control_state: BrowserControlState, #[serde(default)] #[ts(optional = nullable)] pub browser_space_id: Option<String>,
    #[serde(default)] pub tags: Vec<String>,
    #[serde(default)] pub permission_mode: PermissionMode,
    #[serde(default)] pub reasoning_effort: ReasoningEffort,
    #[serde(default)] #[ts(optional = nullable)] pub workspace_root: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub worktree_path: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub worktree_branch: Option<String>,
    pub created_at: String, pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: String, pub name: String, pub provider: String, pub tags: Vec<String>,
    pub billing_multiplier: Option<f64>, pub context_window: Option<u32>, pub input_price_per_1k: Option<f64>,
    pub output_price_per_1k: Option<f64>, #[serde(default)] pub is_estimated: bool,
    #[serde(default)] pub supported_efforts: Vec<ReasoningEffort>,
}
impl Default for ModelSpec {
    fn default() -> Self {
        Self {
        id: DEFAULT_MODEL_ID.into(),
        name: DEFAULT_MODEL_ID.into(),
        provider: String::new(),
        tags: Vec::new(),
        billing_multiplier: None,
        context_window: None,
        input_price_per_1k: None,
        output_price_per_1k: None,
        is_estimated: true,
        supported_efforts: ReasoningEffort::ALL.to_vec(),
        }
    }
}


#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum SkillCategory { #[default] General, Research, Development, Operations, Analysis, Custom }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String, pub title: String, pub subtitle: String, pub icon: String,
    pub system_prompt: String, pub enabled_tools: Vec<String>, pub default_model: String,
    #[serde(default)] pub category: SkillCategory, #[serde(default)] pub tags: Vec<String>,
    #[serde(default)] pub version: String,
    #[serde(default)] #[ts(optional = nullable)] pub recommended_role: Option<String>,
    #[serde(default)] pub allowed_tools: Vec<String>, #[serde(default)] pub checklist: Vec<String>,
    #[serde(default)] pub usage_count: u32, #[serde(default)] pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct GlobalConfig {
    pub gateway_base_url: String, #[serde(default)] pub api_key: String,
    #[serde(default)] pub has_api_key: bool,
    #[serde(default)] pub gateway_transport: GatewayTransport,
    #[serde(default)] pub gateway_migration_notice: bool,
    #[serde(default)] #[ts(optional = nullable)] pub api_key_hint: Option<String>,
    #[serde(default)] pub keychain_degraded: bool, pub global_user_rules: String,
    pub balance_usd: f64, pub default_model: String, pub max_self_heal_retries: u32,
    #[serde(default)] pub default_permission_mode: PermissionMode,
    #[serde(default)] pub command_allow_prefixes: Vec<String>,
    #[serde(default)] pub command_deny_prefixes: Vec<String>,
    #[serde(default)] pub strict_grounding: bool,
    #[serde(default)] #[ts(optional = nullable)] pub auxiliary_model: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub commit_model: Option<String>,
    #[serde(default)] pub default_reasoning_effort: ReasoningEffort,
    #[serde(default = "default_commit_style")] pub commit_style: String,
}
impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            gateway_base_url: DEFAULT_GATEWAY_URL.to_string(), api_key: String::new(), has_api_key: false,
            gateway_transport:GatewayTransport::default(), gateway_migration_notice:false,
            api_key_hint: None, keychain_degraded: false, global_user_rules: String::new(), balance_usd: 0.0,
            default_model: DEFAULT_MODEL_ID.to_string(), max_self_heal_retries: 2,
            default_permission_mode: PermissionMode::Collaborate, command_allow_prefixes: Vec::new(),
            command_deny_prefixes: Vec::new(), strict_grounding: false, auxiliary_model: Some(DEFAULT_MODEL_ID.into()), commit_model: Some(DEFAULT_MODEL_ID.into()),
            default_reasoning_effort: ReasoningEffort::Default, commit_style: default_commit_style(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct TokenBudget {
    pub system_protocol_tokens: u32, pub global_rules_tokens: u32,
    #[serde(alias = "presetTokens")] pub skill_tokens: u32,
    pub history_tokens: u32, pub muted_saved_tokens: u32,
    #[serde(default)] pub compacted_saved_tokens: u32, #[serde(default)] pub active_compactions_count: u32,
    pub summary_tokens: u32,
    #[serde(default)] #[ts(type = "number")] pub rag_tokens: usize,
    #[serde(default, alias = "offloadedRefsCount")] #[ts(type = "number")] pub stored_outputs_count: usize,
    pub total_context_tokens: u32, pub context_window: u32, pub utilization_pct: f64,
    #[serde(default = "default_calibration_factor")] pub calibration_factor: f64,
    #[serde(default)] pub window_is_estimated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum CompactionLevel { ToolOutputTrim, SegmentSummary, DeepSummary }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct CompactionSegment {
    pub id: String, pub conversation_id: String, pub level: CompactionLevel,
    pub start_message_id: String, pub end_message_id: String, pub message_count: u32,
    pub original_tokens: u32, pub compacted_tokens: u32, pub saved_tokens: u32,
    pub summary_text: String, #[serde(default)] pub restored: bool, pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ModelCalibration { pub model_id: String, pub factor: f64, pub sample_count: u32, pub updated_at: String }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct InterruptedRunInfo {
    pub run_id: String, pub conversation_id: String, pub message_id: String,
    #[serde(default)] #[ts(optional = nullable)] pub last_tool_name: Option<String>,
    #[serde(default)] pub had_in_progress_tool: bool, pub interrupted_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ConversationTreeView {
    pub conversation: Conversation, #[ts(type = "Record<string, MessageNode>")] pub nodes: HashMap<String, MessageNode>,
    pub active_path: Vec<MessageNode>, pub budget: TokenBudget, #[serde(default)] pub interrupted_runs: Vec<InterruptedRunInfo>,
}

// --- Run Lifecycle & Ask Contracts ---
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum RunPhase { Idle, CompilingPrompt, Streaming, ExecutingTool, AwaitingApproval, SelfHealing, Completed, Cancelled, Failed, Interrupted }
impl RunPhase {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed | Self::Interrupted)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum RiskCategory { Payment, SendCommunication, DeleteData, #[serde(rename = "captcha_or_2fa")] CaptchaOr2fa, ExternalSubmit, HighRiskSsh, ComputerControl }
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum AskKind { #[default] GuardAction, SiteAccess, EnableCapability, TrustHost }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum RuleLayer { Fixed, Default, Custom }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(tag = "decision", rename_all = "snake_case")]
pub enum AskDecision {
    ApproveOnce, ApproveForRun, ApproveForConversation, AllowSessionPrefix { prefix: String },
    Deny { #[serde(default)] #[ts(optional = nullable)] note: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct AskRequest {
    pub request_id: String, pub conversation_id: String, pub space_id: Option<String>,
    #[serde(default)] pub kind: AskKind, pub category: RiskCategory, pub summary: String,
    #[serde(default)] pub why_asked: String,
    #[serde(default)] #[ts(optional = nullable)] pub rule_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub rule_layer: Option<RuleLayer>,
    #[serde(default)] #[ts(optional = nullable)] pub matched_snippet: Option<String>,
    #[serde(default)] pub merged_items: Vec<String>, pub target_url: Option<String>,
    pub actions_preview: Vec<String>, pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(tag = "type", rename_all = "snake_case")]
pub enum BrowserAction {
    Navigate { url: String },
    Wait { #[ts(optional = nullable)] selector: Option<String>, #[ts(optional = nullable, type = "number | null")] ms: Option<u64> },
    Fill { selector: String, value: String }, Click { selector: String },
    Snapshot { #[serde(alias = "maxChars")] #[ts(optional = nullable, type = "number | null")] max_chars: Option<usize> }, Screenshot,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum BrowserSpaceStatus { Idle, Busy, AwaitingApproval, Closed }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct BrowserSpaceState {
    pub space_id: String, pub conversation_id: Option<String>, pub url: String, pub title: String,
    pub status: BrowserSpaceStatus, pub last_snapshot_summary: Option<String>,
    pub screenshot_base64: Option<String>, #[serde(default)] #[ts(optional = nullable)] pub notice: Option<String>, pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct BrowserExecResult {
    pub space_id: String, pub url: String, pub title: String, pub semantic_snapshot: String,
    pub screenshot_base64: Option<String>, pub cleaned_up: bool, pub step_logs: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct BrowserExecRequest {
    pub conversation_id: Option<String>, pub space_id: String,
    pub actions: Vec<BrowserAction>, #[serde(default)] pub task_done_cleanup: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct DirectDelegation { pub role_id: String, pub task: String }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SendMessageRequest {
    pub conversation_id: String, pub parent_id: Option<String>, pub content: String,
    pub model: Option<String>, #[serde(alias = "presetId")] pub skill_id: Option<String>,
    #[serde(default)] pub attachments: Vec<Attachment>,
    #[serde(default)] pub enable_thinking: bool, #[serde(default)] pub enable_browser: bool,
    #[serde(default)] #[ts(optional = nullable)] pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default)] pub direct_delegations: Vec<DirectDelegation>, #[serde(default)] pub preload_skills: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RetryMessageRequest {
    pub conversation_id: String, pub target_assistant_id: String, pub model: String,
    #[serde(default)] pub enable_thinking: bool, #[serde(default)] pub enable_browser: bool,
    #[serde(default)] #[ts(optional = nullable)] pub reasoning_effort: Option<ReasoningEffort>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RunStartedResponse {
    pub run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] #[ts(optional = nullable)] pub user_message_id: Option<String>,
    pub assistant_message_id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct PromptEnhanceResult { pub enhanced_prompt: String, pub model: String }

// --- Stage 5 Contracts: 6.4 Capabilities, 6.6 Memory Palace, 6.7 Browser ---
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum CapabilityKind { Browser, Ssh, Computer }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ConversationCapability { pub conversation_id: String, pub capability: CapabilityKind, pub granted_at: String }
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum BrowserControlState { #[default] Idle, Agent, HandedOff, User }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct BrowserProfileInfo { pub id: String, pub name: String, pub is_default: bool }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SitePermission { pub conversation_id: String, pub origin: String, pub granted_at: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct BrowserHandOffInfo { pub space_id: String, pub reason: String, pub url: String, pub instructions: String }
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum MemoryBackendKind { #[default] EmbeddedSqlite, Qdrant }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct PalaceConfig {
    pub id: String, pub name: String, #[serde(default)] pub backend: MemoryBackendKind,
    #[serde(default)] #[ts(optional = nullable)] pub external_url: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub external_api_key: Option<String>,
    #[serde(default)] pub has_external_api_key: bool, #[serde(skip)] #[ts(skip)] pub embedding_model: String,
    pub embedding_dim: u32, pub chunk_size: u32, pub chunk_overlap: u32,
    #[serde(default)] pub keyword_only: bool, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum MemorySource { AutoDistill, #[default] ExplicitUser, ExplicitModel, ToolArtifact }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub id: String, pub palace_id: String, pub room: String, pub content: String,
    #[serde(default)] pub source: MemorySource,
    #[serde(default)] #[ts(optional = nullable)] pub conversation_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub message_id: Option<String>, pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct MemorySearchHit {
    pub entry: MemoryEntry, #[serde(default)] pub score: f32,
    #[ts(type = "number")] pub tokens: usize, #[serde(default)] pub vec: Vec<f32>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ConversationPalaceMount { pub conversation_id: String, pub palace_id: String, pub mounted_at: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct StoredOutput {
    pub ref_id: String, pub source: String, pub preview: String, pub content: String,
    #[ts(type = "number")] pub total_chars: usize, pub created_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum SshHostState { #[default] Disconnected, Connecting, Connected, DirectAvailable, Reconnecting, Failed }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SshPortForward { pub local_port: u16, pub remote_port: u16, pub requested_local_port: u16, #[serde(default)] #[ts(optional = nullable)] pub notice: Option<String> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SshHostConfig {
    pub id: String, pub alias: String, pub label: String,
    #[serde(default = "default_true")] pub read_only_mode: bool, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SshHostSummary {
    pub id: String, pub alias: String, pub label: String, pub read_only_mode: bool,
    pub state: SshHostState, pub last_error: Option<String>, pub updated_at: String,
    #[serde(default)] pub forwards: Vec<SshPortForward>, #[serde(default)] #[ts(optional = nullable)] pub reconnect_attempt: Option<u32>, #[serde(default)] #[ts(optional = nullable)] pub reconnect_since: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SshConfigAlias { pub alias: String, pub host_name: Option<String>, pub user: Option<String>, pub port: Option<u16> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SshExecRequest { pub conversation_id: Option<String>, pub profile_id: String, pub command: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct SshExecResult {
    pub profile_id: String, pub host: String, pub command: String, pub exit_code: i32,
    pub stdout: String, pub stderr: String, #[serde(alias = "offloadedRefId")] pub stored_output_id: Option<String>,
    #[ts(type = "number")] pub duration_ms: u64,
}

// --- Stage 7 Contracts: 6.9 MCP Plugins, 6.10 Rules/Roles, 7.3 Telemetry, 7.6 Diagnose ---
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum PluginStatus { #[default] ManifestPending, ToolsPending, Enabled, Disabled, Tampered }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String, pub name: String, pub version: String, pub description: String,
    pub command: String, #[serde(default)] pub args: Vec<String>, pub entry_path: String,
    #[serde(default)] pub env_allowlist: Vec<String>,
    #[serde(default)] pub manifest_hash: String, #[serde(default)] pub entry_hash: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct PluginToolInfo {
    pub plugin_id: String, pub name: String, pub description: String,
    #[ts(type = "Record<string, unknown>")] pub input_schema: Value, #[serde(default)] pub auto_approve: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct PluginRecord {
    pub manifest: PluginManifest, pub status: PluginStatus, #[serde(default)] pub tools: Vec<PluginToolInfo>,
    #[serde(default)] #[ts(optional = nullable)] pub last_error: Option<String>, #[serde(default)] pub updated_at: String,
}
/// Compiler-enforced user rule action (Section 6.10): NO `Allow` variant exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum UserRuleAction { Ask, Deny }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct GuardRuleSummary { pub id: String, pub layer: RuleLayer, pub category: RiskCategory, pub description: String, pub editable: bool }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct UserGuardRule {
    pub id: String, pub name: String, pub target: String, pub pattern: String,
    pub action: UserRuleAction, #[serde(default = "default_true")] pub enabled: bool, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct GuardRuleException {
    pub id: String, pub rule_id: String, pub scope: String,
    #[serde(default)] pub note: String, #[serde(default)] pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct GuardRulesSnapshot {
    pub fixed_rules: Vec<GuardRuleSummary>, pub default_rules: Vec<GuardRuleSummary>,
    pub exceptions: Vec<GuardRuleException>, pub user_rules: Vec<UserGuardRule>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct CustomRoleConfig {
    pub id: String, pub name: String, pub description: String, pub system_prompt: String,
    pub allowed_tools: Vec<String>, pub max_tool_steps: u32,
    #[ts(type = "number")] pub max_duration_secs: u64, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct AgentRoleInfo {
    pub id: String, pub name: String, pub description: String, pub system_prompt: String,
    pub allowed_tools: Vec<String>, pub max_tool_steps: u32,
    #[ts(type = "number")] pub max_duration_secs: u64, pub is_builtin: bool,
    #[serde(default)] #[ts(optional = nullable)] pub template_version: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum HealthCheckStatus { Ok, Warn, Error }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct HealthCheckItem {
    pub subsystem: String, pub status: HealthCheckStatus, pub message: String,
    #[serde(default)] #[ts(optional = nullable)] pub error_code: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct DiagnoseReport { pub checked_at: String, pub overall: HealthCheckStatus, pub items: Vec<HealthCheckItem> }

// --- Goal v0.3.0 Contracts: Feedback, Monitor, Schedules, Todos, Tasks, Code Metrics, Versions ---
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum FeedbackStatus { #[default] Open, Triaged, Resolved }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct FeedbackReport {
    pub id: String, pub title: String, pub description: String,
    #[serde(default)] #[ts(optional = nullable)] pub error_code: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub source_file: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub source_line: Option<u32>,
    #[serde(default)] #[ts(optional = nullable)] pub module_path: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub run_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub conversation_id: Option<String>,
    #[serde(default)] pub tags: Vec<String>, #[serde(default)] pub status: FeedbackStatus,
    #[serde(default)] pub platform: String, #[serde(default)] pub app_version: String,
    #[serde(default)] pub diagnostics_json: String, pub created_at: String, pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ErrorHotspot {
    pub error_code: String, #[serde(default)] #[ts(optional = nullable)] pub source_file: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub source_line: Option<u32>,
    #[serde(default)] #[ts(optional = nullable)] pub module_path: Option<String>,
    pub count: u32, pub last_seen_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct MetricBucket { pub label: String, pub run_count: u32, pub error_count: u32, pub total_tokens: u32, pub avg_duration_ms: u32 }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct MonitorDashboardSnapshot {
    pub total_runs: u32, pub failed_runs: u32, pub open_feedback: u32, pub total_tokens: u32, pub avg_run_ms: u32,
    pub hotspots: Vec<ErrorHotspot>, pub buckets: Vec<MetricBucket>, pub recent_feedback: Vec<FeedbackReport>, pub generated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct VersionMilestone {
    pub version: String, pub tag: String, pub title: String, pub summary: String, pub released_at: String, #[serde(default)] pub changes: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScheduleTrigger { Interval { secs: u32 }, Cron { expr: String }, Once { #[serde(rename = "runAt")] run_at: String } }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ScheduleJob {
    pub id: String, pub name: String, pub prompt: String,
    #[serde(default)] #[ts(optional = nullable)] pub skill_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub role_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub conversation_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub model: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub timeout_secs: Option<u32>,
    pub trigger: ScheduleTrigger, #[serde(default = "default_true")] pub enabled: bool, #[serde(default)] pub tags: Vec<String>,
    #[serde(default)] #[ts(optional = nullable)] pub next_run_at: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub last_run_at: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub last_status: Option<String>,
    #[serde(default)] pub run_count: u32, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ScheduleRunRecord {
    pub id: String, pub job_id: String, #[serde(default)] #[ts(optional = nullable)] pub run_id: Option<String>,
    pub status: String, #[serde(default)] pub summary: String, #[serde(default)] #[ts(optional = nullable)] pub error_code: Option<String>,
    pub started_at: String, #[serde(default)] #[ts(optional = nullable)] pub finished_at: Option<String>, #[serde(default)] pub duration_ms: u32,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum TodoPriority { Low, #[default] Medium, High, Urgent }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct TodoItem {
    pub id: String, pub title: String, #[serde(default)] pub done: bool, #[serde(default)] pub priority: TodoPriority, #[serde(default)] pub tags: Vec<String>,
    #[serde(default)] #[ts(optional = nullable)] pub due_at: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub linked_task_id: Option<String>,
    #[serde(default)] pub created_at: String, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum WorkTaskStatus { #[default] Todo, InProgress, Review, Done, Blocked }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct WorkTaskItem {
    pub id: String, #[serde(default)] #[ts(optional = nullable)] pub parent_id: Option<String>,
    pub title: String, #[serde(default)] pub description: String, #[serde(default)] pub status: WorkTaskStatus,
    #[serde(default)] #[ts(optional = nullable)] pub assigned_role: Option<String>, #[serde(default)] pub tags: Vec<String>,
    #[serde(default)] pub acceptance_criteria: Vec<String>, #[serde(default)] pub evidence_refs: Vec<String>,
    #[serde(default)] #[ts(optional = nullable)] pub linked_run_id: Option<String>,
    #[serde(default)] pub progress_pct: u8, #[serde(default)] pub created_at: String, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct ReuseMetric { pub module_path: String, pub import_count: u32, pub lines: u32 }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct CodeMetricsSnapshot {
    pub total_files: u32, pub total_loc: u32, pub rust_loc: u32, pub ts_loc: u32, pub test_loc: u32,
    pub kernel_loc: u32, pub max_file_loc: u32, pub max_file_path: String, pub completeness_pct: u8,
    pub top_reused: Vec<ReuseMetric>, pub generated_at: String,
}

// --- Round 3 v0.4.0 Contracts: Workspace/Git/CLI, Managed Terminal, Plan-First Workflow, Background Tasks ---
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct GitCheckpoint {
    pub id: String, pub conversation_id: String, pub label: String, pub snapshot_ref: String,
    pub files_changed: u32, pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct WorkspaceStatus {
    pub root_path: String, #[serde(default)] #[ts(optional = nullable)] pub worktree_path: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub branch: Option<String>, pub is_git_repo: bool,
    pub dirty_count: u32, #[serde(default)] pub changed_files: Vec<String>,
    #[serde(default)] pub context_files: Vec<String>, #[serde(default)] pub checkpoints: Vec<GitCheckpoint>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct TerminalExecRequest {
    #[serde(default)] #[ts(optional = nullable)] pub exec_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub conversation_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub cwd: Option<String>,
    pub command: String, #[serde(default)] #[ts(optional = nullable)] pub timeout_secs: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct TerminalExecResult {
    pub exec_id: String, pub cwd: String, pub command: String, pub exit_code: i32,
    pub stdout: String, pub stderr: String,
    #[serde(default, alias = "offloadedRefId")] #[ts(optional = nullable)] pub stored_output_id: Option<String>, pub duration_ms: u32,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum WorkflowStage { #[default] Plan, AwaitingApproval, Execute, Verify, Completed, Cancelled }
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct WorkflowPlanStep {
    pub id: String, pub title: String, #[serde(default)] pub done: bool,
    #[serde(default)] #[ts(optional = nullable)] pub verify_cmd: Option<String>,
    #[serde(default)] pub detail: String, #[serde(default)] pub files: Vec<String>,
    #[serde(default)] pub commands: Vec<String>, #[serde(default)] pub risk: String,
    #[serde(default)] #[ts(optional = nullable)] pub evidence: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct WorkflowState {
    pub conversation_id: String, #[serde(default)] pub stage: WorkflowStage,
    #[serde(default)] pub summary: String, #[serde(default)] pub steps: Vec<WorkflowPlanStep>,
    #[serde(default)] pub verification: Vec<String>, #[serde(default)] pub open_questions: Vec<String>,
    #[serde(default)] pub grounding_warnings: Vec<String>, #[serde(default)] pub read_files: Vec<String>,
    #[serde(default)] pub verified_commands: Vec<String>, #[serde(default)] pub updated_at: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum BackgroundTaskKind { AgentRun, SubAgent, Schedule, Terminal, Ssh, Plugin, Workflow }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")]
pub enum BackgroundTaskStatus { Queued, Running, AwaitingApproval, Completed, Cancelled, Failed, MayStillBeRunning }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct BackgroundTaskInfo {
    pub task_id: String, pub kind: BackgroundTaskKind, pub title: String, pub status: BackgroundTaskStatus,
    #[serde(default)] #[ts(optional = nullable)] pub conversation_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub run_id: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub progress_pct: Option<u8>,
    #[serde(default)] #[ts(optional = nullable)] pub stage: Option<String>,
    #[serde(default)] pub log_summary: String, pub started_at: String, pub updated_at: String,
    #[serde(default)] pub cancellable: bool,
}
/// `BackgroundTaskInfo.task_id` values whose suffix names the owner that can cancel them
/// (GOV-004). This is the only place that formats or parses these prefixes in Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutedTaskId<'a> { BackgroundCommand(&'a str), Terminal(&'a str), Fanout(&'a str) }
impl<'a> RoutedTaskId<'a> {
    fn prefix(self) -> &'static str { match self { Self::BackgroundCommand(_) => "bgcmd:", Self::Terminal(_) => "term:", Self::Fanout(_) => "fanout:" } }
    pub fn owner_id(self) -> &'a str { match self { Self::BackgroundCommand(id) | Self::Terminal(id) | Self::Fanout(id) => id } }
    pub fn task_id(self) -> String { format!("{}{}", self.prefix(), self.owner_id()) }
    pub fn parse(task_id: &'a str) -> Option<Self> {
        let kinds: [fn(&'a str) -> Self; 3] = [Self::BackgroundCommand, Self::Terminal, Self::Fanout];
        kinds.into_iter().find_map(|make| task_id.strip_prefix(make("").prefix()).filter(|id| !id.is_empty()).map(make))
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct WorkspaceHookSummary {
    pub source: String, pub event: String, pub command: String,
    #[serde(default)] #[ts(optional = nullable)] pub glob: Option<String>,
    pub timeout_secs: u32, pub trusted: bool, pub approved: bool,
    #[serde(default)] #[ts(optional = nullable)] pub config_sha256: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct DiffLine { pub kind: String, #[ts(optional = nullable)] pub old_line: Option<u32>, #[ts(optional = nullable)] pub new_line: Option<u32>, pub text: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct DiffHunk { pub header: String, pub lines: Vec<DiffLine> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct DiffFile { pub path: String, pub status: String, pub additions: u32, pub deletions: u32, pub hunks: Vec<DiffHunk> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct StructuredDiff { pub scope: String, pub is_git_repo: bool, #[ts(optional = nullable)] pub base_ref: Option<String>, #[ts(optional = nullable)] pub head_ref: Option<String>, #[ts(optional = nullable)] pub notice: Option<String>, pub files: Vec<DiffFile> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct CommitMessageDraft { pub subject: String, pub body: String, pub model: String }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct FanoutBranchSummary { pub branch_id: String, pub model_id: String, pub branch_name: String, pub worktree_path: String, pub status: String, pub reply: String, #[serde(default)] #[ts(optional = nullable)] pub error: Option<String>, #[serde(default)] pub verification_status: String, #[serde(default)] pub diff: String, #[serde(default)] pub changed_files: Vec<String>, #[serde(default)] pub prompt_tokens: u32, #[serde(default)] pub completion_tokens: u32, #[serde(default)] #[ts(type = "number")] pub duration_ms: u64 }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct FanoutSessionView { pub session_id: String, pub conversation_id: String, pub workspace_root: String, pub prompt: String, pub base_checkpoint_id: String, pub base_sha: String, pub status: String, #[serde(default)] #[ts(optional = nullable)] pub merged_branch_id: Option<String>, #[serde(default)] #[ts(optional = nullable)] pub pre_merge_checkpoint_id: Option<String>, #[serde(default)] #[ts(optional = nullable)] pub merge_outcome: Option<crate::ports::WorktreeMergeOutcome>, #[serde(default)] pub branches: Vec<FanoutBranchSummary>, pub created_at: String, pub updated_at: String }
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "snake_case")] pub enum QueuedMessageStatus { #[default] Pending, AwaitingConfirmation, Dispatched, Completed, Cancelled }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct QueuedMessage { pub id: String, pub conversation_id: String, pub content: String, #[serde(default)] pub attachments: Vec<Attachment>, #[serde(default)] pub status: QueuedMessageStatus, #[serde(default)] #[ts(optional = nullable)] pub dispatched_run_id: Option<String>, #[serde(default)] pub created_at: String, #[serde(default)] pub updated_at: String }
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct MessageQueueSnapshot { pub conversation_id: String, #[serde(default)] pub paused: bool, #[serde(default)] #[ts(optional = nullable)] pub pause_reason: Option<String>, #[serde(default)] pub items: Vec<QueuedMessage> }
