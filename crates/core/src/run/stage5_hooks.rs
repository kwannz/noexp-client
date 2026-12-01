//! Stage 5 runner orchestration hooks:
//! - Browser HandOff / TakeOver / normal-end `finish_space` lifecycle (Section 6.7 / R-09)
//! - Per-turn L5 Memory Palace recall with `run_trace` recording (Section 6.6)
//! - Level-4 pure-user automatic distillation after Level-3 compaction (Section 6.6)
//! - Dynamic active tool flags combining conversation capabilities, browser availability & palaces

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kernel::{
    BrowserControlState, BrowserDriver, CapabilityKind, CompactionLevel, CompactionSegment,
    Embedder, EventSink, HarnessEvent, HarnessPhase, MemorySearchHit, MemoryStore, MessageNode,
    MessageRole, ScenarioPreset, SshHostState, Store,
};

use crate::context::recall::{
    auto_distill_pure_user_memories, recall_mounted_memories, DistillableTurn,
    DEFAULT_RECALL_BUDGET_TOKENS, DEFAULT_RECALL_LIMIT,
};
use crate::run::events::{emit_error, RunTraceRecorder};
use crate::run::protocol_helpers::is_browser_tool_enabled;
use crate::run::runner::PreparedRun;
use crate::tools::plugin_tool::{LEGACY_PLUGIN_TOOL_PREFIX, PLUGIN_TOOL_PREFIX};
use crate::tools::spec::ActiveToolFlags;
use crate::tools::SshManager;

/// Returns true for tools whose output comes from untrusted external sources (browser pages,
/// remote SSH hosts, stored external tool outputs, or third-party MCP plugins). Executing any of
/// these marks the current run as `tainted_by_untrusted = true` so subsequent `remember` calls
/// require `AskGate`.
pub(crate) fn is_untrusted_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "ego_browser_run"
            | "ssh_exec"
            | "fetch_ref"
            | "workspace_read_file"
            | "workspace_terminal_exec"
            | "computer_observe"
            | "computer_act"
            | "computer_screenshot"
    ) || tool_name.starts_with(PLUGIN_TOOL_PREFIX)
        || tool_name.starts_with(LEGACY_PLUGIN_TOOL_PREFIX)
}

/// Checks whether this conversation already processed untrusted external/workspace tool output
/// in an earlier run so subsequent runs in the same conversation still enforce `AskGate` on `remember`.
pub(crate) fn conversation_has_prior_untrusted_taint(
    store: &dyn Store,
    conversation_id: &str,
    history_nodes: &[MessageNode],
) -> bool {
    if history_nodes.iter().any(|n| n.role == MessageRole::Tool) {
        return true;
    }
    match store.list_run_trace(None, Some(conversation_id), 2000) {
        Ok(traces) => traces.iter().any(|t| {
            t.event == "tool_start"
                && t.summary.strip_prefix("tool=").is_some_and(|rest| {
                    let tool = rest.split_whitespace().next().unwrap_or("");
                    is_untrusted_tool(tool) || tool == "delegate"
                })
        }),
        Err(err) => {
            tracing::warn!(
                code = "MEM-012",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to inspect prior run_trace for untrusted taint; defaulting to tainted=true"
            );
            true
        }
    }
}

/// Resolves mounted palaces for a conversation and identifies which ones are `keyword_only`.
pub(crate) fn load_mounted_palace_context(
    store: &dyn Store,
    conversation_id: &str,
) -> (Vec<String>, HashSet<String>) {
    let mounts = match store.list_conversation_palaces(conversation_id) {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "MEM-010",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list mounted palaces for conversation"
            );
            return (Vec::new(), HashSet::new());
        }
    };
    let mut palace_ids = Vec::with_capacity(mounts.len());
    let mut keyword_only = HashSet::new();
    for mount in mounts {
        match store.get_palace(&mount.palace_id) {
            Ok(cfg) => {
                if cfg.keyword_only {
                    keyword_only.insert(cfg.id.clone());
                }
                palace_ids.push(cfg.id);
            }
            Err(err) => {
                tracing::warn!(
                    code = "MEM-011",
                    palace_id = %mount.palace_id,
                    error = %err,
                    "Skipping missing mounted palace during context load"
                );
            }
        }
    }
    (palace_ids, keyword_only)
}

/// If the conversation previously handed off browser control (`BrowserControlState::HandedOff`),
/// explicitly calls `take_over_space` at the start of the new turn to reclaim control (Section 6.7 / R-09).
pub(crate) async fn resume_handed_off_browser_if_needed(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    conversation_id: &str,
    browser_control_state: BrowserControlState,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) {
    if browser_control_state != BrowserControlState::HandedOff {
        return;
    }
    let spaces = match browser.list_spaces().await {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "BRW-032",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list browser spaces while resuming HandedOff conversation"
            );
            return;
        }
    };
    let mut took_over_any = false;
    for space in spaces
        .into_iter()
        .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
    {
        match browser.take_over_space(&space.space_id).await {
            Ok(updated) => {
                took_over_any = true;
                sink.emit(HarnessEvent::BrowserSpaceUpdated(updated));
                trace.record(
                    HarnessPhase::CompilingPrompt,
                    0,
                    0,
                    0,
                    "browser_take_over",
                    None,
                    format!("space_id={}", space.space_id),
                );
            }
            Err(err) => {
                tracing::warn!(
                    code = "BRW-033",
                    conversation_id = %conversation_id,
                    space_id = %space.space_id,
                    error = %err,
                    "take_over_space failed when resuming HandedOff browser space"
                );
            }
        }
    }
    let next_state = if took_over_any {
        BrowserControlState::Agent
    } else {
        BrowserControlState::Idle
    };
    if let Err(err) = store.update_conversation_browser_state(conversation_id, None, Some(next_state)) {
        tracing::warn!(
            code = "BRW-034",
            conversation_id = %conversation_id,
            error = %err,
            "Failed to update conversation browser control state after take_over"
        );
    }
}

/// Releases noexp-created browser TaskSpaces when a root run completes normally (Section 6.7 / R-09).
/// Never called on errors, cancellations, or `HandedOff` endings.
pub(crate) async fn finish_conversation_browser_spaces_on_normal_end(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    conversation_id: &str,
    trace: &RunTraceRecorder<'_>,
) {
    let spaces = match browser.list_spaces().await {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "BRW-035",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list browser spaces on normal run completion"
            );
            return;
        }
    };
    let mut finished_any = false;
    for space in spaces
        .into_iter()
        .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
    {
        match browser.finish_space(&space.space_id).await {
            Ok(true) => {
                finished_any = true;
                trace.record(
                    HarnessPhase::Completed,
                    0,
                    0,
                    0,
                    "browser_space_finished",
                    None,
                    format!("space_id={}", space.space_id),
                );
            }
            Ok(false) => {}
            Err(err) => {
                tracing::warn!(
                    code = "BRW-036",
                    conversation_id = %conversation_id,
                    space_id = %space.space_id,
                    error = %err,
                    "Failed to finish browser space on normal run completion"
                );
            }
        }
    }
    if finished_any {
        if let Err(err) = store.update_conversation_browser_state(
            conversation_id,
            None,
            Some(BrowserControlState::Idle),
        ) {
            tracing::warn!(
                code = "BRW-037",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to reset conversation browser control state to Idle"
            );
        }
    }
}

/// Runs automatic L5 Memory Palace recall for the latest user query and records recalled
/// palace/entry IDs in `run_trace` (Section 6.6 L484).
pub(crate) async fn recall_l5_memories_for_turn(
    mounted_palace_ids: &[String],
    keyword_only_palaces: &HashSet<String>,
    memory_store: Option<&Arc<dyn MemoryStore>>,
    embedder: Option<&Arc<dyn Embedder>>,
    history_nodes: &[MessageNode],
    trace: &RunTraceRecorder<'_>,
) -> Vec<MemorySearchHit> {
    if mounted_palace_ids.is_empty() {
        return Vec::new();
    }
    let Some(mem_store) = memory_store else {
        return Vec::new();
    };
    let Some(latest_user_query) = history_nodes
        .iter()
        .rev()
        .find(|n| n.role == MessageRole::User && !n.muted_from_context)
        .map(|n| n.content.trim())
        .filter(|q| !q.is_empty())
    else {
        return Vec::new();
    };

    match recall_mounted_memories(
        mounted_palace_ids,
        keyword_only_palaces,
        mem_store.as_ref(),
        embedder.map(|e| e.as_ref()),
        latest_user_query,
        None,
        DEFAULT_RECALL_BUDGET_TOKENS,
        DEFAULT_RECALL_LIMIT,
    )
    .await
    {
        Ok(hits) => {
            if !hits.is_empty() {
                let ids: Vec<String> = hits
                    .iter()
                    .map(|h| format!("{}:{}", h.entry.palace_id, h.entry.id))
                    .collect();
                trace.record(
                    HarnessPhase::CompilingPrompt,
                    0,
                    0,
                    0,
                    "memory_recalled",
                    None,
                    format!("count={} entries={}", hits.len(), ids.join(",")),
                );
            }
            hits
        }
        Err(err) => {
            tracing::warn!(
                code = "MEM-020",
                error = %err,
                "Automatic L5 memory recall failed; continuing turn without recalled memories"
            );
            trace.record(
                HarnessPhase::CompilingPrompt,
                0,
                0,
                0,
                "memory_recall_failed",
                Some(err.code()),
                err.to_string(),
            );
            Vec::new()
        }
    }
}

/// Level 4 automatic memory distillation triggered after Level 3 compaction (Section 6.6 L477):
/// Extracts ONLY pure untainted `MessageRole::User` utterances from compacted segments and
/// writes them to `mounted_palace_ids[0]`. Failure never blocks compaction or the turn,
/// but emits a non-blocking notice and records the failure in logs + `run_trace`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn maybe_auto_distill_level4_after_compaction(
    mounted_palace_ids: &[String],
    keyword_only_palaces: &HashSet<String>,
    memory_store: Option<&Arc<dyn MemoryStore>>,
    embedder: Option<&Arc<dyn Embedder>>,
    history_nodes: &[MessageNode],
    segments_created: &[CompactionSegment],
    prepared: &PreparedRun,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) {
    let Some(writable_palace) = mounted_palace_ids.first() else {
        return;
    };
    let Some(mem_store) = memory_store else {
        return;
    };
    let summary_segments: Vec<&CompactionSegment> = segments_created
        .iter()
        .filter(|s| {
            matches!(
                s.level,
                CompactionLevel::SegmentSummary | CompactionLevel::DeepSummary
            )
        })
        .collect();
    if summary_segments.is_empty() {
        return;
    }

    let idx_by_id: HashMap<&str, usize> = history_nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();

    let mut distill_turns: Vec<DistillableTurn> = Vec::new();
    for seg in summary_segments {
        let (Some(&s_idx), Some(&e_idx)) = (
            idx_by_id.get(seg.start_message_id.as_str()),
            idx_by_id.get(seg.end_message_id.as_str()),
        ) else {
            continue;
        };
        let (lo, hi) = if s_idx <= e_idx {
            (s_idx, e_idx)
        } else {
            (e_idx, s_idx)
        };
        let slice = &history_nodes[lo..=hi];
        let segment_has_tool_output = slice.iter().any(|n| n.role == MessageRole::Tool);
        for node in slice {
            distill_turns.push(DistillableTurn {
                message_id: node.id.clone(),
                role: node.role,
                content: node.content.clone(),
                tainted_by_untrusted: segment_has_tool_output || node.role != MessageRole::User,
            });
        }
    }

    if distill_turns.is_empty() {
        return;
    }

    let keyword_only = keyword_only_palaces.contains(writable_palace);
    match auto_distill_pure_user_memories(
        writable_palace,
        &prepared.conversation_id,
        &distill_turns,
        mem_store.as_ref(),
        embedder.map(|e| e.as_ref()),
        keyword_only,
    )
    .await
    {
        Ok(saved) => {
            if !saved.is_empty() {
                trace.record(
                    HarnessPhase::CompilingPrompt,
                    0,
                    0,
                    0,
                    "memory_auto_distilled",
                    None,
                    format!("palace={} count={}", writable_palace, saved.len()),
                );
            }
        }
        Err(err) => {
            tracing::warn!(
                code = "MEM-021",
                palace = %writable_palace,
                conversation_id = %prepared.conversation_id,
                error = %err,
                "Level 4 auto-distillation failed after compaction; continuing without blocking"
            );
            trace.record(
                HarnessPhase::CompilingPrompt,
                0,
                0,
                0,
                "memory_auto_distill_failed",
                Some(err.code()),
                err.to_string(),
            );
            emit_error(
                sink,
                prepared,
                &format!("这次没能写入记忆 ({err})"),
                None,
                false,
            );
        }
    }
}

/// Computes canonical `ActiveToolFlags` merging preset/composer flags, conversation-level
/// capability grants (`request_capability`), host binary availability (`ego-browser`), SSH
/// profile status, and mounted Memory Palaces.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn compute_active_tool_flags(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    ssh: &SshManager,
    conversation_id: &str,
    preset: Option<&ScenarioPreset>,
    composer_enable_browser: bool,
    has_offloaded_refs: bool,
    mounted_palace_ids: &[String],
    has_memory_store: bool,
) -> ActiveToolFlags {
    let granted_caps = match store.list_conversation_capabilities(conversation_id) {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "CAP-010",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list conversation capabilities"
            );
            Vec::new()
        }
    };
    let browser_granted = granted_caps
        .iter()
        .any(|c| c.capability == CapabilityKind::Browser);
    let ssh_granted = granted_caps
        .iter()
        .any(|c| c.capability == CapabilityKind::Ssh);

    let browser_available = browser.is_available().await;
    let enable_browser = browser_available
        && (is_browser_tool_enabled(preset, composer_enable_browser) || browser_granted);

    let (has_any_ssh_profiles, has_connected_ssh) = match ssh.list_profiles().await {
        Ok(profiles) => {
            let any = !profiles.is_empty();
            let connected = profiles.iter().any(|p| {
                matches!(
                    p.state,
                    SshHostState::Connected | SshHostState::DirectAvailable
                )
            });
            (any, connected)
        }
        Err(err) => {
            tracing::warn!(
                code = "SSH-011",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list SSH profiles while computing active tools"
            );
            (false, false)
        }
    };
    let enable_ssh = has_connected_ssh || (has_any_ssh_profiles && ssh_granted);

    let has_mounted_palaces = has_memory_store && !mounted_palace_ids.is_empty();
    let allow_request_capability =
        (browser_available && !enable_browser) || (has_any_ssh_profiles && !enable_ssh);

    ActiveToolFlags {
        enable_browser,
        enable_ssh,
        has_offloaded_refs,
        has_mounted_palaces,
        has_writable_palace: has_mounted_palaces,
        allow_request_capability,
    }
}
