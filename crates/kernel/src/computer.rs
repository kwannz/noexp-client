//! 职责：定义桌面控制（Computer Use / `cua-driver`）跨 crate 共享的数据契约与 `ComputerDriver` 端口。
//! 边界与依赖：位于 `crates/kernel` 纯数据与端口层，不依赖任何外部运行时或子进程模块。
//! 核心不变量/约束：动作结果语义由封闭枚举 `CuaActionEffect` 表达，未知/畸形驱动载荷一律在驱动边界报 `CMP-068`；所有 `ts-rs` 导出保持零 `bigint`。

use crate::error::AppResult;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

fn default_true() -> bool {
    true
}

/// Closed outcome classification reported by `cua-driver` MCP `ActionResult.effect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CuaActionEffect {
    Confirmed,
    Partial,
    Unverifiable,
    SuspectedNoop,
    Refused,
}

impl CuaActionEffect {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Partial => "partial",
            Self::Unverifiable => "unverifiable",
            Self::SuspectedNoop => "suspected_noop",
            Self::Refused => "refused",
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ComputerPermissionState {
    Granted,
    Denied,
    #[default]
    Unknown,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerPermissions {
    #[serde(default)]
    pub accessibility: ComputerPermissionState,
    #[serde(default)]
    pub screen_recording: ComputerPermissionState,
    #[serde(default)]
    pub automation: ComputerPermissionState,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerStatus {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub binary_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub platform: Option<String>,
    #[serde(default)]
    pub permissions: ComputerPermissions,
    #[serde(default)]
    pub supported_surfaces: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub detail: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerWindowInfo {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub pid: u32,
    pub visible: bool,
    pub is_focused: bool,
    pub accessible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub bounds: Option<ComputerBounds>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ComputerTreeDiffKind {
    Added,
    Removed,
    Modified,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerTreeDiffEntry {
    pub kind: ComputerTreeDiffKind,
    pub path: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub ref_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub old_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub new_value: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerTreeDiff {
    pub baseline_snapshot_id: String,
    pub current_snapshot_id: String,
    pub changed: bool,
    pub added_count: u32,
    pub removed_count: u32,
    pub modified_count: u32,
    pub unchanged_count: u32,
    pub truncated: bool,
    pub summary: String,
    #[serde(default)]
    pub changes: Vec<ComputerTreeDiffEntry>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerSnapshotRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub window_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub window_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub root_ref: Option<String>,
    #[serde(default = "default_true")]
    pub interactive_only: bool,
    #[serde(default = "default_true")]
    pub compact: bool,
    #[serde(default)]
    pub skeleton: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub max_depth: Option<u32>,
    #[serde(default)]
    pub include_bounds: bool,
    #[serde(default)]
    pub diff_from_last: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub timeout_ms: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerSnapshotResult {
    pub snapshot_id: String,
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub window_id: Option<String>,
    pub surface: String,
    pub complete: bool,
    pub ref_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable, type = "Record<string, unknown> | null")]
    pub tree: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub diff: Option<ComputerTreeDiff>,
    pub captured_at: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ComputerAction {
    #[serde(rename_all = "camelCase")]
    Click {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Type {
        #[serde(alias = "target_ref")]
        target_ref: String,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    SetValue {
        #[serde(alias = "target_ref")]
        target_ref: String,
        value: String,
    },
    #[serde(rename_all = "camelCase")]
    Clear {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Focus {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Select {
        #[serde(alias = "target_ref")]
        target_ref: String,
        value: String,
    },
    #[serde(rename_all = "camelCase")]
    Toggle {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Check {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Uncheck {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Expand {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Collapse {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    ScrollTo {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Scroll {
        #[serde(alias = "target_ref")]
        target_ref: String,
        direction: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        amount: Option<u32>,
    },
    #[serde(rename_all = "camelCase")]
    RightClick {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    DoubleClick {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    TripleClick {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    Hover {
        #[serde(alias = "target_ref")]
        target_ref: String,
    },
    #[serde(rename_all = "camelCase")]
    PressKey {
        combo: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        app: Option<String>,
        #[serde(default, alias = "window_id", skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        window_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MouseClick {
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        button: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        count: Option<u32>,
    },
    #[serde(rename_all = "camelCase")]
    FocusWindow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        app: Option<String>,
        #[serde(default, alias = "window_id", skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        window_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        title: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    LaunchApp {
        app: String,
        #[serde(default)]
        activate: bool,
    },
    #[serde(rename_all = "camelCase")]
    CloseApp {
        app: String,
        #[serde(default)]
        force: bool,
    },
    #[serde(rename_all = "camelCase")]
    #[ts(skip)]
    Drag {
        #[serde(alias = "from_x")]
        from_x: f64,
        #[serde(alias = "from_y")]
        from_y: f64,
        #[serde(alias = "to_x")]
        to_x: f64,
        #[serde(alias = "to_y")]
        to_y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<String>,
    },
}
impl ComputerAction {
    pub fn requires_foreground_escalation(&self) -> bool {
        matches!(
            self,
            Self::DoubleClick { .. }
                | Self::TripleClick { .. }
                | Self::Hover { .. }
                | Self::MouseClick { .. }
                | Self::Drag { .. }
                | Self::FocusWindow { .. }
                | Self::LaunchApp { activate: true, .. }
        )
    }
    pub fn supports_noop_verification(&self) -> bool {
        matches!(
            self,
            Self::Click { .. }
                | Self::Type { .. }
                | Self::SetValue { .. }
                | Self::Clear { .. }
                | Self::Select { .. }
                | Self::Toggle { .. }
                | Self::Check { .. }
                | Self::Uncheck { .. }
                | Self::Expand { .. }
                | Self::Collapse { .. }
                | Self::Scroll { .. }
                | Self::RightClick { .. }
                | Self::PressKey { .. }
                | Self::DoubleClick { .. }
                | Self::TripleClick { .. }
                | Self::MouseClick { .. }
                | Self::Drag { .. }
        )
    }
    pub fn action_name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::SetValue { .. } => "set-value",
            Self::Clear { .. } => "clear",
            Self::Focus { .. } => "focus",
            Self::Select { .. } => "select",
            Self::Toggle { .. } => "toggle",
            Self::Check { .. } => "check",
            Self::Uncheck { .. } => "uncheck",
            Self::Expand { .. } => "expand",
            Self::Collapse { .. } => "collapse",
            Self::Scroll { .. } => "scroll",
            Self::ScrollTo { .. } => "scroll-to",
            Self::RightClick { .. } => "right-click",
            Self::PressKey { .. } => "press",
            Self::DoubleClick { .. } => "double-click",
            Self::TripleClick { .. } => "triple-click",
            Self::Hover { .. } => "hover",
            Self::MouseClick { .. } => "mouse-click",
            Self::Drag { .. } => "drag",
            Self::FocusWindow { .. } => "focus-window",
            Self::LaunchApp { .. } => "launch",
            Self::CloseApp { .. } => "close-app",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerActionRequest {
    pub action: ComputerAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub app: Option<String>,
    #[serde(default, alias = "window_id", skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub window_id: Option<String>,
    #[serde(
        default,
        alias = "window_title",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional = nullable)]
    pub window_title: Option<String>,
    #[serde(
        default,
        alias = "target_label",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional = nullable)]
    pub target_label: Option<String>,
    #[serde(default)]
    pub headed: bool,
    #[serde(default = "default_true", alias = "verify_effect")]
    pub verify_effect: bool,
    #[serde(default, alias = "timeout_ms", skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub timeout_ms: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerActionResult {
    pub ok: bool,
    pub command: String,
    pub headed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(skip)]
    pub effect: Option<CuaActionEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub delivery: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub retry: Option<String>,
    pub suspected_noop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub noop_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub tree_diff: Option<ComputerTreeDiff>,
    #[serde(default)]
    pub opened_surfaces: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable, type = "Record<string, unknown> | null")]
    pub raw_data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub error_message: Option<String>,
    pub executed_at: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerScreenshotRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub app: Option<String>,
    #[serde(default, alias = "window_id", skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub window_id: Option<String>,
    #[serde(
        default,
        alias = "window_title",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional = nullable)]
    pub window_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub screen: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerScreenshotResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub window_id: Option<String>,
    pub mime_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub scale_factor: Option<f64>,
    pub base64_png: String,
    pub captured_at: String,
}
#[async_trait]
pub trait ComputerDriver: Send + Sync {
    async fn is_available(&self) -> bool;
    async fn status(&self) -> AppResult<ComputerStatus>;
    async fn list_windows(&self, app: Option<&str>) -> AppResult<Vec<ComputerWindowInfo>>;
    async fn snapshot(&self, req: &ComputerSnapshotRequest) -> AppResult<ComputerSnapshotResult>;
    async fn execute_action(&self, req: &ComputerActionRequest) -> AppResult<ComputerActionResult>;
    async fn screenshot(
        &self,
        req: &ComputerScreenshotRequest,
    ) -> AppResult<ComputerScreenshotResult>;
    async fn cancel_active(&self) -> AppResult<bool>;
    async fn health_check(&self) -> AppResult<String> {
        let st = self.status().await?;
        Ok(if st.available {
            format!(
                "cua-driver {} ready ({})",
                st.version.as_deref().unwrap_or("unknown"),
                st.platform.as_deref().unwrap_or("unknown")
            )
        } else {
            // Unavailable covers a missing binary and an installed one whose status call failed
            // (for example a denied permission); report the reason status found.
            format!(
                "cua-driver unavailable: {}",
                st.detail.as_deref().unwrap_or("no reason reported")
            )
        })
    }
}
