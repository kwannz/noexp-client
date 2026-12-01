//! Canonical Computer Use agent tools (`computer_observe`, `computer_act`, `computer_screenshot`).
//!
//! Wires `ComputerDriver` (backed by `vercel-labs/agent-desktop`) through:
//! - Hard privacy/dangerous-op guardrails (`crate::guard::computer_guard`)
//! - Unified `AskGate` HITL escalation for foreground (`--headed`) & guarded actions
//! - Incremental `treeDiff` and post-action `suspectedNoop` reporting

use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::store_large_output;
use crate::guard::computer_guard::{
    assess_computer_action, effective_action_target, retain_discoverable_windows,
    enforce_computer_target_privacy, ComputerGuardDecision,
};
use crate::guard::{AskGate, AskOutcome};
use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::spec::ToolSpec;
use kernel::{
    AppError, AppResult, CapabilityKind, ComputerAction, ComputerActionRequest, ComputerDriver,
    ComputerWindowInfo, ComputerScreenshotRequest, ComputerSnapshotRequest, ComputerSnapshotResult, EventSink,
    RunEvent, RunPhase, RunPhasePayload, StoredOutput, Store, ToolCallRequest,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

pub const COMPUTER_OBSERVE_TOOL_NAME: &str = "computer_observe";
pub const COMPUTER_ACT_TOOL_NAME: &str = "computer_act";
pub const COMPUTER_SCREENSHOT_TOOL_NAME: &str = "computer_screenshot";

pub fn is_computer_tool_name(name: &str) -> bool {
    matches!(
        name,
        COMPUTER_OBSERVE_TOOL_NAME | COMPUTER_ACT_TOOL_NAME | COMPUTER_SCREENSHOT_TOOL_NAME
    )
}

pub fn computer_observe_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "mode": {
                "type": "string",
                "enum": ["status", "windows", "snapshot"],
                "description": "Observation mode: 'status' checks permissions/runtime, 'windows' lists open desktop windows, 'snapshot' captures the accessibility tree with @ref IDs."
            },
            "app": {
                "type": "string",
                "description": "Application display name or bundle ID (e.g. 'Calculator', 'Notes')."
            },
            "window_id": {
                "type": "string",
                "description": "Window ID from mode='windows' (e.g. 'w-4521')."
            },
            "window_title": {
                "type": "string",
                "description": "Optional window title for privacy validation."
            },
            "surface": {
                "type": "string",
                "description": "Optional AX surface: window, menu, menubar, sheet, popover, alert, dock."
            },
            "root_ref": {
                "type": "string",
                "description": "Qualified @ref from a prior snapshot to drill into a subtree."
            },
            "interactive_only": {
                "type": "boolean",
                "description": "Keep interactive elements only (default true)."
            },
            "compact": {
                "type": "boolean",
                "description": "Collapse single-child wrappers (default true)."
            },
            "skeleton": {
                "type": "boolean",
                "description": "Shallow overview with children_count on truncated branches."
            },
            "max_depth": {
                "type": "integer",
                "description": "Maximum tree traversal depth (1-32)."
            },
            "include_bounds": {
                "type": "boolean",
                "description": "Include logical coordinate bounds when needed."
            },
            "diff_from_last": {
                "type": "boolean",
                "description": "Return incremental treeDiff against the last snapshot of this scope instead of resending the entire tree."
            }
        },
        "required": ["mode"],
        "additionalProperties": false
    })
}

pub fn computer_act_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "object",
                "required": ["type"],
                "properties": {
                    "type": {
                        "type": "string",
                        "enum": [
                            "click", "type", "set_value", "clear", "focus", "select",
                            "toggle", "check", "uncheck", "expand", "collapse",
                            "scroll", "scroll_to", "right_click", "press_key",
                            "double_click", "triple_click", "hover", "mouse_click",
                            "focus_window", "launch_app", "close_app"
                        ]
                    }
                },
                "description": "Tagged ComputerAction object. Ref actions take targetRef ('@<snap>:eN'); type adds text; set_value/select add value; scroll adds direction ('up'|'down'|'left'|'right') and optional amount; press_key takes combo (and optional app/windowId); mouse_click takes x, y, optional button ('left'|'right'|'middle'), count; focus_window takes optional app/windowId/title; launch_app takes app and optional activate; close_app takes app and optional force."
            },
            "app": {
                "type": "string",
                "description": "Target application name for guardrails and post-action treeDiff verification."
            },
            "window_id": {
                "type": "string",
                "description": "Target window ID for guardrails and post-action treeDiff verification."
            },
            "window_title": {
                "type": "string",
                "description": "Target window title for privacy guardrail checks."
            },
            "target_label": {
                "type": "string",
                "description": "Accessible label/name of the target UI control."
            },
            "headed": {
                "type": "boolean",
                "description": "Default false (strict headless semantic background). Setting true requests user confirmation before escalating to foreground physical mouse/keyboard input."
            },
            "verify_effect": {
                "type": "boolean",
                "description": "Default true: run post-action treeDiff verification and report suspectedNoop if the UI did not change."
            },
            "timeout_ms": {
                "type": "integer",
                "description": "Optional action timeout in milliseconds."
            }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

pub fn computer_screenshot_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "app": {
                "type": "string",
                "description": "Application name to screenshot."
            },
            "window_id": {
                "type": "string",
                "description": "Window ID from computer_observe(mode='windows')."
            },
            "window_title": {
                "type": "string",
                "description": "Window title for privacy verification."
            },
            "screen": {
                "type": "integer",
                "description": "Display index (0 = primary) when capturing a full display."
            }
        },
        "additionalProperties": false
    })
}

/// Canonical `ToolSpec` declarations for Computer Use (identical for OpenAI and Claude).
pub fn computer_tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: COMPUTER_OBSERVE_TOOL_NAME,
            description: "Observe local desktop applications via accessibility tree (agent-desktop): check permissions/status, list windows, or capture AX snapshot with @ref IDs and incremental treeDiff. Prefer shell/workspace/ego_browser_run before desktop GUI.",
            parameters: computer_observe_schema(),
        },
        ToolSpec {
            name: COMPUTER_ACT_TOOL_NAME,
            description: "Operate a desktop application control via agent-desktop. Runs strictly headless in the background by default, runs post-action treeDiff verification (reporting suspectedNoop if nothing changed), blocks sensitive apps/dangerous shortcuts, and requires explicit user approval before foreground (--headed) escalation.",
            parameters: computer_act_schema(),
        },
        ToolSpec {
            name: COMPUTER_SCREENSHOT_TOOL_NAME,
            description: "Capture a PNG screenshot of a desktop application window or display as visual fallback when the accessibility tree is insufficient. Sensitive privacy/payment windows are blocked.",
            parameters: computer_screenshot_schema(),
        },
    ]
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ComputerObserveArgs {
    mode: String,
    #[serde(default)]
    app: Option<String>,
    #[serde(default, alias = "window_id")]
    window_id: Option<String>,
    #[serde(default, alias = "window_title")]
    window_title: Option<String>,
    #[serde(default)]
    surface: Option<String>,
    #[serde(default, alias = "root_ref")]
    root_ref: Option<String>,
    #[serde(default = "default_true", alias = "interactive_only")]
    interactive_only: bool,
    #[serde(default = "default_true")]
    compact: bool,
    #[serde(default)]
    skeleton: bool,
    #[serde(default, alias = "max_depth")]
    max_depth: Option<u32>,
    #[serde(default, alias = "include_bounds")]
    include_bounds: bool,
    #[serde(default, alias = "diff_from_last")]
    diff_from_last: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ComputerActArgs {
    action: ComputerAction,
    #[serde(default)]
    app: Option<String>,
    #[serde(default, alias = "window_id")]
    window_id: Option<String>,
    #[serde(default, alias = "window_title")]
    window_title: Option<String>,
    #[serde(default, alias = "target_label")]
    target_label: Option<String>,
    #[serde(default)]
    headed: bool,
    #[serde(default = "default_true", alias = "verify_effect")]
    verify_effect: bool,
    #[serde(default, alias = "timeout_ms")]
    timeout_ms: Option<u32>,
}

fn default_true() -> bool {
    true
}

fn emit_phase(
    sink: &dyn EventSink,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    phase: RunPhase,
    detail: Option<String>,
) {
    sink.emit(RunEvent::Phase(RunPhasePayload {
        run_id: run_id.to_string(),
        conversation_id: conversation_id.to_string(),
        message_id: message_id.to_string(),
        phase,
        detail,
        seq: None,
        terminal: phase.is_terminal(),
    }));
}

/// Returns the window metadata that may be exposed to the UI and the model.
/// Internal physical-target verification uses the full OS inventory.
pub async fn list_permitted_computer_windows(
    driver: &dyn ComputerDriver,
    app: Option<&str>,
    title: Option<&str>,
) -> AppResult<Vec<ComputerWindowInfo>> {
    enforce_computer_target_privacy(app, title)?;
    let mut windows = driver.list_windows(app).await?;
    retain_discoverable_windows(&mut windows);
    Ok(windows)
}

/// Resolves target window metadata against live `list_windows` and fails closed on errors
/// or unknown `window_id` so callers cannot bypass the privacy blacklist by omitting or
/// spoofing `app` / `window_title`.
pub async fn verify_computer_target_privacy(
    driver: &dyn ComputerDriver,
    app: Option<&str>,
    window_id: Option<&str>,
    window_title: Option<&str>,
    surface: Option<&str>,
    check_all_visible: bool,
) -> AppResult<()> {
    enforce_computer_target_privacy(app, window_title)?;
    let wid = window_id.map(str::trim).filter(|w| !w.is_empty());
    let clean_app = app.map(str::trim).filter(|a| !a.is_empty());
    let is_shell_surface = surface
        .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "dock" | "menu-bar-extras"))
        .unwrap_or(false);
    if is_shell_surface && wid.is_none() && !check_all_visible {
        return Ok(());
    }

    let windows = driver.list_windows(None).await.map_err(|err| {
        AppError::coded(
            "CMP-040",
            kernel::ErrorClass::UserFixable,
            format!("Blocked desktop access: failed to verify live window privacy ({err})"),
        )
    })?;

    if check_all_visible {
        for w in windows.iter().filter(|w| w.visible || w.is_focused) {
            enforce_computer_target_privacy(Some(&w.app_name), Some(&w.title))?;
        }
    }

    if let Some(target_wid) = wid {
        let Some(found) = windows.iter().find(|w| w.id == target_wid) else {
            return Err(AppError::coded(
                "CMP-040",
                kernel::ErrorClass::UserFixable,
                format!(
                    "Blocked desktop access: window_id '{target_wid}' not found in live window list to verify privacy"
                ),
            ));
        };
        enforce_computer_target_privacy(Some(&found.app_name), Some(&found.title))?;
        return Ok(());
    }

    if let Some(target_app) = clean_app {
        let matching: Vec<_> = windows
            .iter()
            .filter(|w| w.app_name.eq_ignore_ascii_case(target_app))
            .cloned()
            .collect();
        let resolved = if !matching.is_empty() {
            matching
        } else {
            // Caller may have passed a macOS bundle ID (e.g. `com.google.Chrome`) that does not
            // match `w.app_name` in `list_windows(None)`. Resolve explicitly via the driver.
            match driver.list_windows(Some(target_app)).await {
                Ok(scoped) => scoped,
                Err(err) if err.to_string().contains("APP_NOT_FOUND") => Vec::new(),
                Err(err) => {
                    return Err(AppError::coded(
                        "CMP-040",
                        kernel::ErrorClass::UserFixable,
                        format!(
                            "Blocked desktop access: failed to verify live window privacy for '{target_app}' ({err})"
                        ),
                    ));
                }
            }
        };
        if !resolved.is_empty() {
            let focused: Vec<_> = resolved.iter().filter(|w| w.is_focused).collect();
            let to_check: Vec<_> = if !focused.is_empty() {
                focused
            } else {
                let visible: Vec<_> = resolved.iter().filter(|w| w.visible).collect();
                if !visible.is_empty() {
                    visible
                } else {
                    resolved.iter().collect()
                }
            };
            for w in to_check {
                enforce_computer_target_privacy(Some(&w.app_name), Some(&w.title))?;
            }
        }
        return Ok(());
    }

    for focused in windows.iter().filter(|w| w.is_focused) {
        enforce_computer_target_privacy(Some(&focused.app_name), Some(&focused.title))?;
    }
    Ok(())
}

/// Defense-in-depth post-snapshot check inspecting `snap.app`, root AX tree window title,
/// and top-level/window diff entries.
pub fn verify_computer_snapshot_result_privacy(snap: &ComputerSnapshotResult) -> AppResult<()> {
    let tree_title = snap
        .tree
        .as_ref()
        .and_then(|t| t.get("name").or_else(|| t.get("title")))
        .and_then(Value::as_str);
    enforce_computer_target_privacy(Some(&snap.app), tree_title)?;
    if let Some(diff) = &snap.diff {
        for entry in &diff.changes {
            if !entry.path.contains('/') || entry.role.eq_ignore_ascii_case("window") {
                enforce_computer_target_privacy(Some(&snap.app), entry.name.as_deref())?;
            }
        }
    }
    Ok(())
}

/// Complete post-snapshot privacy verification: validates the captured payload and, when
/// `diff_from_last` omits `snap.tree` or `root_ref` targeted a window without an explicit
/// `window_id`, re-checks the resolved live window against `list_windows`.
pub async fn verify_computer_snapshot_after_capture(
    driver: &dyn ComputerDriver,
    req: &ComputerSnapshotRequest,
    snap: &ComputerSnapshotResult,
) -> AppResult<()> {
    verify_computer_snapshot_result_privacy(snap)?;
    let used_root_ref_without_wid = req
        .root_ref
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        && req
            .window_id
            .as_deref()
            .is_none_or(|s| s.trim().is_empty());
    if snap.tree.is_none() || used_root_ref_without_wid {
        let app_arg = (!snap.app.trim().is_empty()).then_some(snap.app.as_str());
        let wid_arg = snap
            .window_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if wid_arg.is_some() || app_arg.is_some() {
            verify_computer_target_privacy(
                driver,
                app_arg,
                wid_arg,
                None,
                Some(&snap.surface),
                false,
            )
            .await?;
        }
    }
    Ok(())
}

/// Executes a guarded desktop action through the unified `AskGate` and `ComputerDriver`.
#[allow(clippy::too_many_arguments)]
pub async fn execute_guarded_computer_action(
    driver: &dyn ComputerDriver,
    approvals: &AskGate,
    run_id: Option<&str>,
    conversation_id: &str,
    message_id: Option<&str>,
    req: ComputerActionRequest,
    mut cancel_rx: Option<&mut watch::Receiver<bool>>,
    sink: &dyn EventSink,
) -> AppResult<Result<kernel::ComputerActionResult, Option<String>>> {
    if let Some(rx) = cancel_rx.as_ref() {
        if *rx.borrow() {
            return Ok(Err(None));
        }
    }

    let (eff_app, eff_wid, eff_title) = effective_action_target(&req);
    let untargeted_mouse = matches!(req.action, ComputerAction::MouseClick { .. })
        && eff_app.is_none()
        && eff_wid.is_none();
    verify_computer_target_privacy(
        driver,
        eff_app,
        eff_wid,
        eff_title,
        None,
        untargeted_mouse,
    )
    .await?;
    if req.app.as_deref() != eff_app
        || req.window_id.as_deref() != eff_wid
        || req.window_title.as_deref() != eff_title
    {
        enforce_computer_target_privacy(req.app.as_deref(), req.window_title.as_deref())?;
    }

    let mut effective_req = req;
    match assess_computer_action(&effective_req) {
        ComputerGuardDecision::HardDeny { code, reason } => {
            return Err(AppError::coded(
                code,
                kernel::ErrorClass::UserFixable,
                reason,
            ));
        }
        ComputerGuardDecision::RequireAsk(finding) => {
            if let (Some(rid), Some(mid)) = (run_id, message_id) {
                emit_phase(
                    sink,
                    rid,
                    conversation_id,
                    mid,
                    RunPhase::AwaitingApproval,
                    Some(finding.summary.clone()),
                );
            }
            let escalate = finding.escalate_to_headed;
            let approval_req = finding.into_approval_request(conversation_id.to_string());
            match approvals
                .ask_and_wait(run_id, approval_req, cancel_rx.as_deref_mut(), sink)
                .await
            {
                AskOutcome::Approved { .. } => {
                    if escalate {
                        effective_req.headed = true;
                    }
                    if let (Some(rid), Some(mid)) = (run_id, message_id) {
                        emit_phase(
                            sink,
                            rid,
                            conversation_id,
                            mid,
                            RunPhase::ExecutingTool,
                            Some(format!(
                                "Approval granted; executing computer action '{}'",
                                effective_req.action.action_name()
                            )),
                        );
                    }
                }
                AskOutcome::Denied { error, .. } => return Err(error),
                AskOutcome::Cancelled => return Ok(Err(None)),
            }
        }
        ComputerGuardDecision::AllowHeadless => {
            effective_req.headed = false;
        }
    }

    let res = if let Some(cancel) = cancel_rx {
        let mut cancel_clone = cancel.clone();
        tokio::select! {
            biased;
            changed = cancel_clone.changed() => {
                if changed.is_ok() && *cancel_clone.borrow() {
                    if let Err(err) = driver.cancel_active().await {
                        tracing::debug!(code = "CMP-070", error = %err, "Failed cancelling active computer action");
                    }
                    return Ok(Err(Some("Computer action cancelled".to_string())));
                }
                driver.execute_action(&effective_req).await?
            }
            outcome = driver.execute_action(&effective_req) => outcome?,
        }
    } else {
        driver.execute_action(&effective_req).await?
    };

    Ok(Ok(res))
}

fn maybe_offload_computer_payload(
    store: Option<&dyn Store>,
    conversation_id: &str,
    tool_name: &str,
    raw: String,
) -> AppResult<String> {
    let Some(store) = store else {
        return Ok(raw);
    };
    let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
    let ref_id = format!("ref_tool_{short_id}");
    let (inline_text, was_offloaded) =
        store_large_output(&ref_id, &raw, DEFAULT_STORED_OUTPUT_INLINE_CHARS);
    if !was_offloaded {
        return Ok(raw);
    }
    let preview: String = inline_text.chars().take(240).collect();
    let entry = StoredOutput {
        ref_id,
        source: format!("tool:{tool_name}"),
        preview,
        content: raw.clone(),
        total_chars: raw.chars().count(),
        created_at: Utc::now().to_rfc3339(),
    };
    store.save_stored_output_for_conversation(Some(conversation_id), &entry)?;
    Ok(inline_text)
}

/// Dispatches `computer_observe`, `computer_act`, or `computer_screenshot` inside an agent turn.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_computer_agent_tool(
    tc: &ToolCallRequest,
    store: Option<&dyn Store>,
    driver: Option<&dyn ComputerDriver>,
    approvals: &AskGate,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    cancel_rx: &mut watch::Receiver<bool>,
    sink: &dyn EventSink,
) -> AppResult<ToolExecOutcome> {
    if *cancel_rx.borrow() {
        return Ok(ToolExecOutcome::Cancelled(None));
    }
    let Some(computer) = driver else {
        return Err(AppError::coded(
            "CMP-052",
            kernel::ErrorClass::UserFixable,
            "Computer Use driver is not configured in this runtime",
        ));
    };

    if let Some(st) = store {
        let granted = st
            .list_conversation_capabilities(conversation_id)?
            .iter()
            .any(|c| c.capability == CapabilityKind::Computer);
        if !granted {
            return Err(AppError::coded(
                "CMP-043",
                kernel::ErrorClass::UserFixable,
                "Computer Use capability is not enabled for this conversation; invoke request_capability(computer) first",
            ));
        }
    }

    match tc.name.as_str() {
        COMPUTER_OBSERVE_TOOL_NAME => {
            let args: ComputerObserveArgs = serde_json::from_str(&tc.arguments).map_err(|e| {
                AppError::InvalidInput(format!("Invalid computer_observe arguments: {e}"))
            })?;
            match args.mode.as_str() {
                "status" => {
                    let st = computer.status().await?;
                    Ok(ToolExecOutcome::Output(serde_json::to_string(&st)?))
                }
                "windows" => {
                    let windows = list_permitted_computer_windows(
                        computer, args.app.as_deref(), args.window_title.as_deref(),
                    ).await?;
                    Ok(ToolExecOutcome::Output(serde_json::to_string(&windows)?))
                }
                "snapshot" => {
                    verify_computer_target_privacy(
                        computer,
                        args.app.as_deref(),
                        args.window_id.as_deref(),
                        args.window_title.as_deref(),
                        args.surface.as_deref(),
                        false,
                    )
                    .await?;
                    let snap_req = ComputerSnapshotRequest {
                        app: args.app,
                        window_id: args.window_id,
                        window_title: args.window_title,
                        surface: args.surface,
                        root_ref: args.root_ref,
                        interactive_only: args.interactive_only,
                        compact: args.compact,
                        skeleton: args.skeleton,
                        max_depth: args.max_depth,
                        include_bounds: args.include_bounds,
                        diff_from_last: args.diff_from_last,
                        timeout_ms: None,
                    };
                    let snap = computer.snapshot(&snap_req).await?;
                    verify_computer_snapshot_after_capture(computer, &snap_req, &snap).await?;
                    let raw = serde_json::to_string(&snap)?;
                    let bounded = maybe_offload_computer_payload(
                        store,
                        conversation_id,
                        COMPUTER_OBSERVE_TOOL_NAME,
                        raw,
                    )?;
                    Ok(ToolExecOutcome::Output(bounded))
                }
                other => Err(AppError::InvalidInput(format!(
                    "Invalid computer_observe mode '{other}' (expected status, windows, or snapshot)"
                ))),
            }
        }
        COMPUTER_ACT_TOOL_NAME => {
            let args: ComputerActArgs = serde_json::from_str(&tc.arguments).map_err(|e| {
                AppError::InvalidInput(format!("Invalid computer_act arguments: {e}"))
            })?;
            let req = ComputerActionRequest {
                action: args.action,
                app: args.app,
                window_id: args.window_id,
                window_title: args.window_title,
                target_label: args.target_label,
                headed: args.headed,
                verify_effect: args.verify_effect,
                timeout_ms: args.timeout_ms,
            };
            match execute_guarded_computer_action(
                computer,
                approvals,
                Some(run_id),
                conversation_id,
                Some(message_id),
                req,
                Some(cancel_rx),
                sink,
            )
            .await?
            {
                Ok(res) => Ok(ToolExecOutcome::Output(serde_json::to_string(&res)?)),
                Err(reason) => Ok(ToolExecOutcome::Cancelled(reason)),
            }
        }
        COMPUTER_SCREENSHOT_TOOL_NAME => {
            let req: ComputerScreenshotRequest =
                serde_json::from_str(&tc.arguments).map_err(|e| {
                    AppError::InvalidInput(format!("Invalid computer_screenshot arguments: {e}"))
                })?;
            verify_computer_target_privacy(
                computer,
                req.app.as_deref(),
                req.window_id.as_deref(),
                req.window_title.as_deref(),
                None,
                req.screen.is_some(),
            )
            .await?;
            let shot = computer.screenshot(&req).await?;
            let raw = serde_json::to_string(&shot)?;
            let bounded = maybe_offload_computer_payload(
                store,
                conversation_id,
                COMPUTER_SCREENSHOT_TOOL_NAME,
                raw,
            )?;
            Ok(ToolExecOutcome::Output(bounded))
        }
        other => Err(AppError::InvalidInput(format!(
            "Unknown computer tool '{other}'"
        ))),
    }
}

#[cfg(test)]
#[path = "computer_tools_tests.rs"]
mod tests;
