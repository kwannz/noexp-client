//! Memory Palace recall, Level-4 distillation, and active tool flag hooks:
//! - Per-turn L5 Memory Palace recall with `run_trace` recording (Section 6.6)
//! - Level-4 pure-user automatic distillation after Level-3 compaction (Section 6.6)
//! - Dynamic active tool flags combining conversation capabilities, browser availability & palaces

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use kernel::{
    BrowserDriver, CapabilityKind, CompactionLevel, CompactionSegment, Embedder, EventSink,
    RunPhase, MemorySearchHit, MemoryStore, MessageNode, MessageRole, Skill,
    SshHostState, Store,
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

/// Bounded per-conversation store of untrusted texts observed during tool runs
/// (workspace files, terminal outputs, browser pages, SSH outputs, plugins).
pub(crate) type UntrustedCorpusRegistry = Arc<Mutex<HashMap<String, Vec<String>>>>;

const MAX_UNTRUSTED_SNIPPETS_PER_CONV: usize = 32;
const MAX_UNTRUSTED_SNIPPET_CHARS: usize = 8_000;

/// Returns true for tools whose output comes from untrusted external or repository sources
/// (browser pages, remote SSH hosts, stored outputs, workspace files/commands, or third-party
/// MCP plugins). Executing any of these marks the current run as `tainted_by_untrusted = true`
/// and records its output for cross-turn overlap detection so `remember` requires `AskGate` (F4b).
pub(crate) fn is_untrusted_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "ego_browser_run"
            | "ssh_exec"
            | "fetch_ref"
            | "workspace_read_file"
            | "workspace_terminal_exec"
            | "workspace_glob"
            | "workspace_grep"
    ) || tool_name.starts_with(PLUGIN_TOOL_PREFIX)
        || tool_name.starts_with(LEGACY_PLUGIN_TOOL_PREFIX)
}

/// Appends a bounded untrusted tool output snippet to a conversation's in-memory corpus
/// so subsequent turns (and later runs in the same conversation) detect overlap in `remember` (F4b).
pub(crate) fn record_untrusted_snippet(
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
    text: &str,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let clipped: String = trimmed.chars().take(MAX_UNTRUSTED_SNIPPET_CHARS).collect();
    let mut guard = corpus
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let list = guard.entry(conversation_id.to_string()).or_default();
    if list.len() >= MAX_UNTRUSTED_SNIPPETS_PER_CONV {
        list.remove(0);
    }
    list.push(clipped);
}

/// Removes all recorded untrusted snippets for a conversation (called on conversation delete).
pub(crate) fn clear_untrusted_snippets(
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
) {
    let mut guard = corpus
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.remove(conversation_id);
}

/// Builds the full list of untrusted texts for `remember` overlap checking:
/// prior untrusted tool outputs recorded for this conversation, current `<untrusted_project_context>`,
/// and any persisted `MessageRole::Tool` nodes in conversation history.
pub(crate) fn snapshot_untrusted_sources(
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
    project_context_block: Option<&str>,
    history_nodes: &[MessageNode],
) -> Vec<String> {
    let mut sources = {
        let guard = corpus
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.get(conversation_id) {
            Some(list) => list.clone(),
            None => Vec::new(),
        }
    };
    if let Some(block) = project_context_block {
        let trimmed = block.trim();
        if !trimmed.is_empty() {
            sources.push(trimmed.chars().take(MAX_UNTRUSTED_SNIPPET_CHARS).collect());
        }
    }
    for node in history_nodes {
        if node.role == MessageRole::Tool {
            let trimmed = node.content.trim();
            if !trimmed.is_empty() {
                sources.push(trimmed.chars().take(MAX_UNTRUSTED_SNIPPET_CHARS).collect());
            }
        }
    }
    sources
}

/// Checks whether a conversation executed any untrusted tool in an earlier run (via `run_trace`)
/// when the in-memory corpus has no snippets (for example after a server restart).
pub(crate) fn has_prior_untrusted_tool_trace_without_corpus(
    store: &dyn Store,
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
) -> bool {
    let has_in_memory = {
        let guard = corpus
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .get(conversation_id)
            .is_some_and(|list| !list.is_empty())
    };
    if has_in_memory {
        return false;
    }
    match store.list_run_trace(None, Some(conversation_id), 200) {
        Ok(traces) => traces.iter().any(|ev| {
            if ev.event != "tool_done" && ev.event != "tool_start" && ev.event != "sub_tool_done" {
                return false;
            }
            ev.summary
                .split_whitespace()
                .find_map(|tok| tok.strip_prefix("tool="))
                .is_some_and(is_untrusted_tool)
        }),
        Err(err) => {
            tracing::warn!(
                code = "MEM-022",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to inspect run_trace for prior untrusted tools; failing closed for remember"
            );
            true
        }
    }
}

/// Initializes a run's `(untrusted_sources, tainted_by_untrusted)` pair from the per-conversation
/// corpus, `<untrusted_project_context>`, history tool nodes, and post-restart `run_trace` fallback.
fn contains_untrusted_element_tag(text: &str) -> bool {
    text.to_ascii_lowercase().contains("<untrusted_element>")
}

pub(crate) fn init_run_untrusted_state(
    store: &dyn Store,
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
    project_context_block: Option<&str>,
    history_nodes: &[MessageNode],
) -> (Vec<String>, bool) {
    let mut sources = snapshot_untrusted_sources(
        corpus,
        conversation_id,
        project_context_block,
        history_nodes,
    );
    let mut has_untrusted_element = false;
    for node in history_nodes {
        if contains_untrusted_element_tag(&node.content) {
            has_untrusted_element = true;
            let clipped: String = node
                .content
                .trim()
                .chars()
                .take(MAX_UNTRUSTED_SNIPPET_CHARS)
                .collect();
            if !clipped.is_empty() {
                sources.push(clipped);
            }
        }
    }
    let tainted = has_untrusted_element
        || has_prior_untrusted_tool_trace_without_corpus(store, corpus, conversation_id);
    (sources, tainted)
}

/// Records an untrusted tool output into both the per-conversation corpus and the active run's
/// `untrusted_sources` slice when `tool_name` produces untrusted external/repository content.
pub(crate) fn record_tool_untrusted_if_needed(
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
    tool_name: &str,
    raw: &str,
    untrusted_sources: &mut Vec<String>,
) {
    if is_untrusted_tool(tool_name) || tool_name == "delegate" {
        record_untrusted_snippet(corpus, conversation_id, raw);
        let clipped: String = raw.trim().chars().take(MAX_UNTRUSTED_SNIPPET_CHARS).collect();
        if !clipped.is_empty() {
            untrusted_sources.push(clipped);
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
                    RunPhase::CompilingPrompt,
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
                RunPhase::CompilingPrompt,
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
                tainted_by_untrusted: segment_has_tool_output
                    || node.role != MessageRole::User
                    || contains_untrusted_element_tag(&node.content),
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
                    RunPhase::CompilingPrompt,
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
                RunPhase::CompilingPrompt,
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
    preset: Option<&Skill>,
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

    let (has_any_ssh_profiles, has_connected_ssh) = match ssh.probe_profiles_cached().await {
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
