//! 职责：定义 Phase 3 安全 `pi-agent` 混合内核（ADR-018）跨 crate 共享协议类型、侧车清单模型与流式文件 SHA-256 校验函数。
//! 边界与依赖：位于 `crates/kernel`，供 `drivers`、`net`、`store`、`app` 单向引用，不引入跨下层 crate 依赖，也不向 `types.rs` 堆叠字段。
//! 核心不变量/约束：`BeforeToolCallDecision::default()` 强制 fail-closed（`allow == false`）；凭据与单回合代理令牌绝不在 `Debug`/`Display` 明文输出；`sha256_file` 按固定块流式读取以避免百兆二进制全量驻留内存。

#![allow(unexpected_cfgs)]

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use ts_rs::TS;

use crate::events::GatewayReportedUsage;
use crate::secret::Secret;
use crate::types::{Attachment, GatewayTransport, MessageNode, MessageRole, TokenUsage};

/// Response returned immediately when an asynchronous conversation run is accepted and spawned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunStartedResponse {
    pub run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub user_message_id: Option<String>,
    pub assistant_message_id: String,
}

/// Delivery timing for mid-run message injection (`pi` RPC `steer` vs `follow_up`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PiQueueDeliveryMode {
    #[default]
    Steer,
    FollowUp,
}

/// Result of clearing queued messages (`Alt+Up` / `Escape` dequeue back to editor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ClearRunQueueResult {
    pub conversation_id: String,
    pub restored_messages: Vec<String>,
    pub removed_count: u32,
}

/// Persisted tool invocation paired with its output for historical chat tool cards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PersistedToolCall {
    pub call_id: String,
    pub message_id: String,
    pub turn: u32,
    pub tool_name: String,
    pub arguments: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub output: Option<String>,
    #[serde(default)]
    pub is_error: bool,
}

/// Result of `!cmd` / `!!cmd` direct workspace bash execution appended to a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PiUserBashResult {
    pub exec_id: String,
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    #[ts(type = "number")]
    pub duration_ms: u64,
    pub timed_out: bool,
    pub excluded_from_context: bool,
    pub message_node: MessageNode,
}

/// Result of exporting a conversation session via `pi` `export_html` RPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PiExportHtmlResult {
    pub conversation_id: String,
    pub file_name: String,
    pub saved_path: String,
    pub html: String,
}

/// Portable or managed skill discovered for `/skill:<name>` completion and `--skill` injection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PiDiscoveredSkill {
    pub name: String,
    pub description: String,
    pub path: String,
    pub scope: String,
}

/// Zero-loopback-port `ctx.ui.editor` bridge title prefix used between bundled `sidecar/pi-extension` and `app::pi::bridge`.
pub const PI_BRIDGE_TITLE_PREFIX: &str = "__noexp_bridge_v1__:";

/// Sanitizes an MCP server or tool identifier segment using `pi` v1.8.0's exact `[a-zA-Z0-9_]` rule.
pub fn sanitize_mcp_identifier(raw: &str) -> String {
    let out: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "mcp".to_string()
    } else {
        out
    }
}

/// Formats the exact model-facing MCP tool name (`mcp__<server>__<tool>`) registered by `pi` v1.8.0.
pub fn format_mcp_tool_name(plugin_id: &str, tool_name: &str) -> String {
    format!(
        "mcp__{}__{}",
        sanitize_mcp_identifier(plugin_id),
        sanitize_mcp_identifier(tool_name)
    )
}

macro_rules! impl_str_wire {
    ($ty:ty) => {
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}

/// Canonical built-in workspace tools exposed natively by `pi` v1.8.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PiBuiltinTool {
    Read,
    Write,
    Edit,
    Bash,
}

impl PiBuiltinTool {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Edit => "edit",
            Self::Bash => "bash",
        }
    }

    pub fn from_legacy_contract_alias(name: &str) -> Option<Self> {
        match name {
            "workspace_read_file" => Some(Self::Read),
            "workspace_write_file" => Some(Self::Write),
            "workspace_edit_file" => Some(Self::Edit),
            "workspace_terminal_exec" => Some(Self::Bash),
            _ => None,
        }
    }
}

impl FromStr for PiBuiltinTool {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            "edit" => Ok(Self::Edit),
            "bash" => Ok(Self::Bash),
            other => Err(format!("unrecognized pi built-in tool: {other}")),
        }
    }
}

impl_str_wire!(PiBuiltinTool);

/// Normalizes a legacy `workspace_*` function call emitted by contract test gateways into `pi`'s
/// canonical built-in tool iff the legacy name is NOT in `declared_tools` while the target `pi`
/// built-in tool IS declared.
pub fn normalize_legacy_tool_call(
    call_name: &str,
    declared_tools: &[String],
) -> Option<PiBuiltinTool> {
    if declared_tools.iter().any(|name| name == call_name) {
        return None;
    }
    let target = PiBuiltinTool::from_legacy_contract_alias(call_name)?;
    declared_tools
        .iter()
        .any(|name| name == target.as_str())
        .then_some(target)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PiToolResolution {
    DeclaredOrPassThrough,
    NormalizedLegacy(PiBuiltinTool),
}

impl<'a> From<(&'a str, &'a [String])> for PiToolResolution {
    fn from((call_name, declared_tools): (&'a str, &'a [String])) -> Self {
        match normalize_legacy_tool_call(call_name, declared_tools) {
            Some(builtin) => Self::NormalizedLegacy(builtin),
            None => Self::DeclaredOrPassThrough,
        }
    }
}

/// Operations multiplexed over `pi`'s `extension_ui_request` (`method: "editor"`).
/// Accepts both canonical names (`#45`/`#46`) and Stage 3 blueprint aliases (`#38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PiBridgeOp {
    Hello,
    GetProxyToken,
    BeforeToolCall,
    UserBash,
    RecallContext,
    ExecTool,
    CompactionEvent,
}

impl PiBridgeOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::GetProxyToken => "get_proxy_token",
            Self::BeforeToolCall => "before_tool_call",
            Self::UserBash => "user_bash",
            Self::RecallContext => "recall_context",
            Self::ExecTool => "exec_tool",
            Self::CompactionEvent => "compaction_event",
        }
    }

    pub fn editor_title(self) -> String {
        format!("{PI_BRIDGE_TITLE_PREFIX}{}", self.as_str())
    }

    pub fn parse_editor_title(title: &str) -> Option<Self> {
        let suffix = title.strip_prefix(PI_BRIDGE_TITLE_PREFIX)?;
        Self::parse_op_token(suffix)
    }

    fn parse_op_token(token: &str) -> Option<Self> {
        match token.trim() {
            "hello" => Some(Self::Hello),
            "get_proxy_token" | "turn_init" => Some(Self::GetProxyToken),
            "before_tool_call" => Some(Self::BeforeToolCall),
            "user_bash" => Some(Self::UserBash),
            "recall_context" | "context_recall" => Some(Self::RecallContext),
            "exec_tool" | "tool_exec" => Some(Self::ExecTool),
            "compaction_event" | "session_before_compact" => Some(Self::CompactionEvent),
            _ => None,
        }
    }
}

impl FromStr for PiBridgeOp {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse_editor_title(raw)
            .or_else(|| Self::parse_op_token(raw))
            .ok_or_else(|| format!("unrecognized pi bridge op: {raw}"))
    }
}

impl_str_wire!(PiBridgeOp);

/// Typed `ctx.ui.editor` request framing helper pairing `editor_title()` with JSON payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiBridgeEnvelope {
    pub title: String,
    pub payload: Value,
}

impl PiBridgeEnvelope {
    pub fn new(op: PiBridgeOp, payload: Value) -> Self {
        Self {
            title: op.editor_title(),
            payload,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeforeToolCallKind {
    #[default]
    ToolCall,
    UserBash,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeforeToolCallRequest {
    #[serde(default)]
    pub kind: BeforeToolCallKind,
    #[serde(default, alias = "tool_call_id")]
    pub tool_call_id: Option<String>,
    #[serde(default, alias = "tool_name")]
    pub tool_name: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub command: Option<String>,
}

/// Fail-closed tool-execution gate decision returned over stdio JSONL (`ADR-018`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeforeToolCallDecision {
    #[serde(default)]
    pub allow: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub terminate: bool,
    #[serde(default, alias = "checkpoint_ref")]
    pub checkpoint_ref: Option<String>,
    #[serde(default, alias = "mutated_input")]
    pub mutated_input: Option<Value>,
}

impl BeforeToolCallDecision {
    pub fn new(allow: bool, reason: Option<String>) -> Self {
        Self {
            allow,
            reason,
            terminate: false,
            checkpoint_ref: None,
            mutated_input: None,
        }
    }

    pub fn deny(reason: impl Into<String>) -> Self {
        Self::new(false, Some(reason.into()))
    }
}

impl Default for BeforeToolCallDecision {
    fn default() -> Self {
        Self::deny("tool execution blocked by fail-closed default policy")
    }
}

/// Per-run loopback proxy bearer grant delivered exclusively into the bundled extension's JS closure.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiProxyTokenGrant {
    #[serde(alias = "proxy_token", alias = "proxyToken")]
    pub token: String,
    #[serde(alias = "base_url")]
    pub base_url: String,
    #[serde(default, alias = "run_id")]
    pub run_id: String,
}

impl fmt::Debug for PiProxyTokenGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PiProxyTokenGrant")
            .field("token", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .field("run_id", &self.run_id)
            .finish()
    }
}

/// Per-run provider binding for the loopback `pi` gateway proxy (ADR-018). Each grant
/// carries exactly one provider so concurrent runs never share a mutable active provider.
#[derive(Debug, Clone, Default)]
pub struct PiProxyRunSpec {
    pub run_id: String,
    pub conversation_id: String,
    pub provider_id: String,
    pub prompt_cache_key: Option<String>,
    pub declared_tools: Vec<String>,
    pub cancel_rx: Option<watch::Receiver<bool>>,
}

/// Gateway credentials resolved inside Rust memory via `CredentialProvider` (`net` never sees `store`).
#[derive(Debug, Clone)]
pub struct GatewayCredentials {
    pub base_url: String,
    pub api_key: Secret,
    pub transport: GatewayTransport,
    pub extra_headers: Vec<(String, String)>,
}

/// Sideband lifecycle events emitted by `net::pi_gateway_proxy` directly to `app::pi::runtime`.
#[derive(Debug, Clone, PartialEq)]
pub enum PiProxyEvent {
    Notice {
        code: String,
        detail: String,
    },
    TransientError {
        code: String,
        retry_after: Option<Duration>,
    },
    AttemptReset {
        attempt: u32,
        reason_code: String,
    },
    TerminalError {
        code: String,
        detail: String,
        upstream_accepted: bool,
    },
    Usage(GatewayReportedUsage),
}

/// Normalized streaming RPC events decoded from `pi --mode rpc` stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PiSessionEvent {
    AgentStart,
    TurnStart,
    MessageDelta {
        delta: String,
    },
    ReasoningDelta {
        delta: String,
    },
    ToolExecutionStart {
        #[serde(alias = "toolCallId")]
        tool_call_id: String,
        #[serde(alias = "toolName")]
        tool_name: String,
        #[serde(default)]
        args: Value,
    },
    ToolExecutionUpdate {
        #[serde(alias = "toolCallId")]
        tool_call_id: String,
        #[serde(alias = "partialOutput")]
        partial_output: String,
    },
    ToolExecutionEnd {
        #[serde(alias = "toolCallId")]
        tool_call_id: String,
        #[serde(alias = "toolName")]
        tool_name: String,
        #[serde(default, alias = "isError")]
        is_error: bool,
        #[serde(default)]
        result: Value,
    },
    TurnEnd,
    AgentEnd,
    AgentSettled,
    ExtensionUiRequest {
        id: String,
        method: String,
        title: String,
        #[serde(default)]
        prefill: Option<String>,
    },
}

/// Canonical Tier-1 JSONL v3 transcript projection events consumed by `store::pi_sessions`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TranscriptEvent {
    SessionHeader {
        session_id: String,
        version: u32,
        cwd: Option<String>,
        timestamp: String,
    },
    MessageEntry {
        entry_id: String,
        parent_entry_id: Option<String>,
        role: MessageRole,
        model: Option<String>,
        content: String,
        reasoning: Option<String>,
        attachments: Vec<Attachment>,
        token_usage: Option<TokenUsage>,
        created_at: String,
    },
    CompactionEntry {
        entry_id: String,
        parent_entry_id: Option<String>,
        first_kept_entry_id: Option<String>,
        summary: String,
        tokens_before: u32,
        created_at: String,
    },
    BranchSummaryEntry {
        entry_id: String,
        parent_entry_id: Option<String>,
        from_entry_id: String,
        summary: String,
        created_at: String,
    },
}

/// Crash-safe incremental projection cursor tracking how far a `pi` JSONL v3 file is indexed in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionProjectionCursor {
    #[serde(alias = "session_id")]
    pub session_id: String,
    #[serde(alias = "conversation_id")]
    pub conversation_id: String,
    #[serde(alias = "jsonl_path")]
    pub jsonl_path: String,
    #[serde(alias = "indexed_byte_offset")]
    pub indexed_byte_offset: u64,
    #[serde(default, alias = "last_entry_id")]
    pub last_entry_id: Option<String>,
    #[serde(alias = "updated_at")]
    pub updated_at: String,
}

/// Schema of `third_party/pi/manifest.json` embedded by `drivers::pi::manifest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiSidecarManifest {
    pub schema_version: u32,
    pub version: String,
    pub tag: String,
    pub repository: String,
    pub license: String,
    pub copyright: String,
    pub source: PiSourceArchive,
    pub assets: BTreeMap<String, PiPlatformAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiSourceArchive {
    pub asset: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiPlatformAsset {
    pub asset: String,
    pub sha256: String,
    #[serde(default)]
    pub binary_sha256: Option<String>,
    pub size: u64,
    pub format: String,
    pub package_dir: String,
    pub binary: String,
}

/// Streaming lowercase hex FIPS 180-4 SHA-256 digest of a file on disk (64 KiB buffer).
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in hasher.finalize() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiFileDigest(pub String);

impl TryFrom<&Path> for PiFileDigest {
    type Error = io::Error;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        sha256_file(path).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::sha256_hex;

    #[test]
    fn before_tool_call_decision_is_fail_closed_by_default_and_on_empty_json() {
        let default_decision = BeforeToolCallDecision::default();
        assert!(!default_decision.allow);
        assert!(default_decision.reason.is_some());

        let from_empty: BeforeToolCallDecision = serde_json::from_str("{}").expect("empty object");
        assert!(
            !from_empty.allow,
            "missing allow field must default to false"
        );

        let snake_wire: BeforeToolCallDecision = serde_json::from_str(
            r#"{"allow":true,"checkpoint_ref":"cp-1","mutated_input":{"path":"a.rs"}}"#,
        )
        .expect("snake_case aliases");
        assert!(snake_wire.allow);
        assert_eq!(snake_wire.checkpoint_ref.as_deref(), Some("cp-1"));
        assert_eq!(snake_wire.mutated_input.unwrap()["path"], "a.rs");
    }

    #[test]
    fn pi_bridge_op_parses_canonical_titles_and_blueprint_aliases() {
        let pairs = [
            ("__noexp_bridge_v1__:hello", PiBridgeOp::Hello),
            (
                "__noexp_bridge_v1__:get_proxy_token",
                PiBridgeOp::GetProxyToken,
            ),
            ("__noexp_bridge_v1__:turn_init", PiBridgeOp::GetProxyToken),
            (
                "__noexp_bridge_v1__:before_tool_call",
                PiBridgeOp::BeforeToolCall,
            ),
            ("__noexp_bridge_v1__:user_bash", PiBridgeOp::UserBash),
            (
                "__noexp_bridge_v1__:recall_context",
                PiBridgeOp::RecallContext,
            ),
            (
                "__noexp_bridge_v1__:context_recall",
                PiBridgeOp::RecallContext,
            ),
            ("__noexp_bridge_v1__:exec_tool", PiBridgeOp::ExecTool),
            ("__noexp_bridge_v1__:tool_exec", PiBridgeOp::ExecTool),
            (
                "__noexp_bridge_v1__:compaction_event",
                PiBridgeOp::CompactionEvent,
            ),
            (
                "__noexp_bridge_v1__:session_before_compact",
                PiBridgeOp::CompactionEvent,
            ),
        ];
        for (raw, expected) in pairs {
            assert_eq!(raw.parse::<PiBridgeOp>().expect(raw), expected);
            let env = PiBridgeEnvelope::new(expected, serde_json::json!({"ok": true}));
            assert_eq!(
                env.title.parse::<PiBridgeOp>().expect("roundtrip"),
                expected
            );
        }
        assert!("__noexp_bridge_v1__:unknown".parse::<PiBridgeOp>().is_err());
    }

    #[test]
    fn legacy_tool_call_normalizes_only_when_legacy_undeclared_and_pi_builtin_declared() {
        let pi_declared = vec!["read".to_string(), "write".to_string(), "bash".to_string()];
        assert_eq!(
            PiToolResolution::from(("workspace_terminal_exec", pi_declared.as_slice())),
            PiToolResolution::NormalizedLegacy(PiBuiltinTool::Bash)
        );
        assert_eq!(
            PiToolResolution::from(("workspace_read_file", pi_declared.as_slice())),
            PiToolResolution::NormalizedLegacy(PiBuiltinTool::Read)
        );
        assert_eq!(
            PiToolResolution::from(("workspace_edit_file", pi_declared.as_slice())),
            PiToolResolution::DeclaredOrPassThrough
        );

        let both_declared = vec!["workspace_terminal_exec".to_string(), "bash".to_string()];
        assert_eq!(
            PiToolResolution::from(("workspace_terminal_exec", both_declared.as_slice())),
            PiToolResolution::DeclaredOrPassThrough
        );
    }

    #[test]
    fn proxy_token_grant_redacts_debug_output_and_manifest_deserializes() {
        let grant = PiProxyTokenGrant {
            token: "secret-run-bearer-123".to_string(),
            base_url: "http://127.0.0.1:41234/v1".to_string(),
            run_id: "run-1".to_string(),
        };
        let dbg_str = format!("{grant:?}");
        assert!(!dbg_str.contains("secret-run-bearer-123"));
        assert!(dbg_str.contains("[REDACTED]"));

        let manifest_raw = include_str!("../../../third_party/pi/manifest.json");
        let manifest: PiSidecarManifest =
            serde_json::from_str(manifest_raw).expect("parse third_party/pi/manifest.json");
        assert_eq!(manifest.version, "1.8.0");
        assert_eq!(
            manifest.assets["darwin-arm64"].binary_sha256.as_deref(),
            Some("24b988e6dce506cffd16fe663cb737efa6b6415dbfeb82821de0179182c30b58")
        );
    }

    #[test]
    fn sha256_file_streams_multi_chunk_payloads_matching_sha256_hex() {
        let payload: Vec<u8> = (0..(150 * 1024)).map(|i| (i % 251) as u8).collect();
        let tmp_path = std::env::temp_dir().join(format!(
            "noexp-pi-sha256-{}-{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("epoch")
                .as_nanos()
        ));
        std::fs::write(&tmp_path, &payload).expect("write temp payload");
        let file_digest = PiFileDigest::try_from(tmp_path.as_path()).expect("hash file");
        std::fs::remove_file(&tmp_path).expect("cleanup temp payload");
        assert_eq!(file_digest.0, sha256_hex(&payload));
    }
}

#[cfg(test)]
#[path = "pi_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "pi_formal_tests.rs"]
mod formal_kani;
