//! Parallel pre-request context gathering (Card 3.3 / M13 #3).
//!
//! Runs the four independent pre-request stages concurrently via `tokio::join!`:
//!   1. Memory palace recall (L5)       — timeout `MEMORY_RECALL_TIMEOUT`
//!   2. Workspace / Git project context — timeout `WORKSPACE_CONTEXT_TIMEOUT`
//!   3. Available tool capability probe — timeout `TOOL_PROBE_TIMEOUT`
//!   4. Context compaction check        — timeout `COMPACTION_CHECK_TIMEOUT`
//!
//! Invariant (Card 3 / E0): every parallel branch has an explicit named timeout.
//! On timeout, nothing is silently omitted: the omission is logged with a coded
//! warning (`RUN-061`..`RUN-064`), recorded in `run_trace`, and surfaced to the
//! user with an explicit non-terminal notice ("这次没带上").

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use kernel::{
    AppResult, BrowserDriver, Conversation, Embedder, EventSink, GlobalConfig, MemorySearchHit,
    MemoryStore, MessageNode, ModelClient, ModelSpec, RunPhase, Skill, Store, WorkspaceHost,
};

use crate::context::{maybe_compact_context, CompactionReport};
use crate::run::events::{emit_error, RunTraceRecorder};
use crate::run::latency::PreRequestTimings;
use crate::run::memory_recall::{compute_active_tool_flags, recall_l5_memories_for_turn};
use crate::run::runner::PreparedRun;
use crate::run::workspace_hooks::{
    load_project_context_for_conversation, resolve_active_workspace_dir,
};
use crate::tools::spec::ActiveToolFlags;
use crate::tools::SshManager;

pub(crate) const MEMORY_RECALL_TIMEOUT: Duration = Duration::from_millis(1_500);
pub(crate) const WORKSPACE_CONTEXT_TIMEOUT: Duration = Duration::from_millis(2_000);
pub(crate) const TOOL_PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);
pub(crate) const COMPACTION_CHECK_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy)]
pub(crate) struct PreRequestTimeouts {
    pub memory_recall: Duration,
    pub workspace_context: Duration,
    pub tool_probe: Duration,
    pub compaction_check: Duration,
}

impl Default for PreRequestTimeouts {
    fn default() -> Self {
        Self {
            memory_recall: MEMORY_RECALL_TIMEOUT,
            workspace_context: WORKSPACE_CONTEXT_TIMEOUT,
            tool_probe: TOOL_PROBE_TIMEOUT,
            compaction_check: COMPACTION_CHECK_TIMEOUT,
        }
    }
}

pub(crate) struct PreRequestContextBundle {
    pub compact_report: CompactionReport,
    pub recalled_memories: Vec<MemorySearchHit>,
    pub project_context_block: Option<String>,
    pub has_bound_workspace: bool,
    pub tool_flags: ActiveToolFlags,
    pub memory_recall_ms: f64,
    pub workspace_context_ms: f64,
    pub tool_probe_ms: f64,
    pub compaction_check_ms: f64,
    pub omission_notices: Vec<String>,
}

pub(crate) struct GatherContextInput<'a> {
    pub store: &'a dyn Store,
    pub model_client: &'a dyn ModelClient,
    pub browser: &'a dyn BrowserDriver,
    pub ssh: &'a SshManager,
    pub memory_store: Option<&'a Arc<dyn MemoryStore>>,
    pub embedder: Option<&'a Arc<dyn Embedder>>,
    pub workspace_host: Option<&'a dyn WorkspaceHost>,
    pub config: &'a GlobalConfig,
    pub preset: Option<&'a Skill>,
    pub conversation: &'a Conversation,
    pub prepared: &'a PreparedRun,
    pub model_spec: &'a ModelSpec,
    pub base_system_prompt: &'a str,
    pub history_nodes: &'a [MessageNode],
    pub mounted_palace_ids: &'a [String],
    pub keyword_only_palaces: &'a HashSet<String>,
    pub stored_outputs_count: usize,
    pub context_window: u32,
    pub calibration_factor: f64,
    pub window_is_estimated: bool,
    pub cancel_rx: watch::Receiver<bool>,
    pub trace: &'a RunTraceRecorder<'a>,
    pub sink: &'a dyn EventSink,
}

fn emit_omission_notice(
    code: &'static str,
    trace_event: &'static str,
    notice: String,
    prepared: &PreparedRun,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
    omission_notices: &mut Vec<String>,
) {
    tracing::warn!(
        code = code,
        run_id = %prepared.run_id,
        conversation_id = %prepared.conversation_id,
        notice = %notice,
        "Pre-request context branch timed out; explicitly marking as omitted"
    );
    trace.record(
        RunPhase::CompilingPrompt,
        0,
        0,
        0,
        trace_event,
        Some(code),
        notice.clone(),
    );
    emit_error(sink, prepared, &notice, None, false);
    omission_notices.push(notice);
}

pub(crate) async fn gather_pre_request_context(
    input: GatherContextInput<'_>,
    timeouts: PreRequestTimeouts,
) -> AppResult<PreRequestContextBundle> {
    let has_bound_workspace = resolve_active_workspace_dir(input.conversation).is_some();
    let has_offloaded_refs = input.stored_outputs_count > 0;
    let has_memory_store = input.memory_store.is_some();
    let mut compact_cancel_rx = input.cancel_rx;

    let memory_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.memory_recall,
            recall_l5_memories_for_turn(
                input.mounted_palace_ids,
                input.keyword_only_palaces,
                input.memory_store,
                input.embedder,
                input.history_nodes,
                input.trace,
            ),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let workspace_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.workspace_context,
            load_project_context_for_conversation(input.conversation, input.workspace_host),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let tool_probe_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.tool_probe,
            compute_active_tool_flags(
                input.store,
                input.browser,
                input.ssh,
                &input.prepared.conversation_id,
                input.preset,
                input.prepared.enable_browser,
                has_offloaded_refs,
                input.mounted_palace_ids,
                has_memory_store,
            ),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let compaction_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.compaction_check,
            maybe_compact_context(
                input.store,
                input.model_client,
                input.config,
                input.base_system_prompt,
                &input.prepared.conversation_id,
                &input.prepared.model_id,
                Some(input.model_spec),
                input.conversation.rolling_summary.as_deref(),
                input.history_nodes,
                input.stored_outputs_count,
                input.context_window,
                input.calibration_factor,
                input.window_is_estimated,
                &mut compact_cancel_rx,
            ),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let (
        (memory_res, memory_recall_ms),
        (workspace_res, workspace_context_ms),
        (tool_res, tool_probe_ms),
        (compaction_res, compaction_check_ms),
    ) = tokio::join!(memory_fut, workspace_fut, tool_probe_fut, compaction_fut);

    let mut omission_notices = Vec::new();

    let recalled_memories = match memory_res {
        Ok(hits) => hits,
        Err(_) => {
            emit_omission_notice(
                "RUN-061",
                "memory_recall_timeout",
                format!(
                    "记忆检索超时（>{}ms），这次没带上记忆宫殿上下文",
                    timeouts.memory_recall.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            Vec::new()
        }
    };

    let project_context_block = match workspace_res {
        Ok(block) => block,
        Err(_) => {
            emit_omission_notice(
                "RUN-062",
                "workspace_context_timeout",
                format!(
                    "工作区上下文读取超时（>{}ms），这次没带上工作区项目上下文",
                    timeouts.workspace_context.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            None
        }
    };

    let tool_flags = match tool_res {
        Ok(flags) => flags,
        Err(_) => {
            emit_omission_notice(
                "RUN-063",
                "tool_probe_timeout",
                format!(
                    "可用工具探测超时（>{}ms），这次没带上浏览器/SSH 工具状态",
                    timeouts.tool_probe.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            let has_mounted_palaces = has_memory_store && !input.mounted_palace_ids.is_empty();
            ActiveToolFlags {
                enable_browser: false,
                enable_ssh: false,
                has_offloaded_refs,
                has_mounted_palaces,
                has_writable_palace: has_mounted_palaces,
                allow_request_capability: false,
            }
        }
    };

    let compact_report = match compaction_res {
        Ok(inner_res) => inner_res?,
        Err(_) => {
            emit_omission_notice(
                "RUN-064",
                "compaction_check_timeout",
                format!(
                    "上下文整理检查超时（>{}ms），这次没带上自动压缩结果",
                    timeouts.compaction_check.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            CompactionReport::default()
        }
    };

    Ok(PreRequestContextBundle {
        compact_report,
        recalled_memories,
        project_context_block,
        has_bound_workspace,
        tool_flags,
        memory_recall_ms,
        workspace_context_ms,
        tool_probe_ms,
        compaction_check_ms,
        omission_notices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use kernel::{
        BrowserAction, BrowserExecResult, BrowserSpaceState, ExternalCliTool, MemoryEntry,
        MemorySearchHit, MessageRole, ModelStreamRequest, RunEvent, SandboxAvailability,
        SshConfigAlias, SshDriver, SshHostConfig, SshHostState, SshRawOutput, StreamAttemptError,
        StreamAttemptOutput, TerminalExecRequest, TerminalExecResult, WorkspaceStatus,
    };
    use store::SqliteStore;

    struct SlowMemoryStore;

    #[async_trait]
    impl MemoryStore for SlowMemoryStore {
        async fn save(
            &self,
            _entry: &MemoryEntry,
            _embedding: Option<&[f32]>,
        ) -> AppResult<MemoryEntry> {
            unreachable!()
        }
        async fn search(
            &self,
            _palace_id: &str,
            _query: &str,
            _query_vec: Option<&[f32]>,
            _room: Option<&str>,
            _limit: usize,
        ) -> AppResult<Vec<MemorySearchHit>> {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok(Vec::new())
        }
        async fn list(
            &self,
            _palace_id: &str,
            _room: Option<&str>,
            _query: Option<&str>,
            _limit: usize,
        ) -> AppResult<Vec<MemoryEntry>> {
            Ok(Vec::new())
        }
        async fn delete(&self, _palace_id: &str, _entry_id: &str) -> AppResult<bool> {
            Ok(false)
        }
    }

    struct SlowWorkspaceHost;

    #[async_trait]
    impl WorkspaceHost for SlowWorkspaceHost {
        async fn inspect_workspace(
            &self,
            _root_path: &str,
            _worktree_path: Option<&str>,
        ) -> AppResult<WorkspaceStatus> {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok(WorkspaceStatus {
                root_path: "/tmp".to_string(),
                worktree_path: None,
                branch: Some("main".to_string()),
                is_git_repo: true,
                dirty_count: 0,
                changed_files: Vec::new(),
                context_files: Vec::new(),
                checkpoints: Vec::new(),
            })
        }
        async fn create_worktree(&self, _root: &str, _branch: &str) -> AppResult<(String, String)> {
            unreachable!()
        }
        async fn git_diff(&self, _cwd: &str) -> AppResult<String> {
            unreachable!()
        }
        async fn create_checkpoint(
            &self,
            _conversation_id: &str,
            _cwd: &str,
            _label: &str,
        ) -> AppResult<kernel::GitCheckpoint> {
            unreachable!()
        }
        async fn rollback_checkpoint(&self, _cwd: &str, _snapshot_ref: &str) -> AppResult<String> {
            unreachable!()
        }
        async fn exec_terminal(
            &self,
            _req: &TerminalExecRequest,
            _on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
        ) -> AppResult<TerminalExecResult> {
            unreachable!()
        }
        fn sandbox_availability(&self) -> SandboxAvailability {
            SandboxAvailability::Available
        }
        async fn cancel_terminal(&self, _exec_id: &str) -> AppResult<bool> {
            Ok(false)
        }
        async fn probe_cli_agents(&self) -> AppResult<Vec<ExternalCliTool>> {
            Ok(Vec::new())
        }
    }

    struct IdleBrowser;

    #[async_trait]
    impl BrowserDriver for IdleBrowser {
        async fn is_available(&self) -> bool {
            false
        }
        async fn allocate_space(
            &self,
            _conversation_id: Option<String>,
        ) -> Result<BrowserSpaceState, kernel::AppError> {
            unreachable!()
        }
        async fn release_space(&self, _space_id: &str) -> Result<bool, kernel::AppError> {
            Ok(false)
        }
        async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, kernel::AppError> {
            Ok(Vec::new())
        }
        async fn execute_compound_actions(
            &self,
            _space_id: &str,
            _actions: &[BrowserAction],
            _task_done_cleanup: bool,
        ) -> Result<BrowserExecResult, kernel::AppError> {
            unreachable!()
        }
    }

    struct IdleSsh;

    #[async_trait]
    impl SshDriver for IdleSsh {
        fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
            Ok(Vec::new())
        }
        async fn check_state(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
            Ok(SshHostState::Disconnected)
        }
        async fn connect(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
            Ok(SshHostState::Connected)
        }
        async fn disconnect(&self, _host: &SshHostConfig) -> AppResult<()> {
            Ok(())
        }
        async fn run_command(
            &self,
            _host: &SshHostConfig,
            _command: &str,
            _timeout: Duration,
            _cancel: Option<watch::Receiver<bool>>,
        ) -> AppResult<SshRawOutput> {
            unreachable!()
        }
    }

    struct NoopModelClient;

    #[async_trait]
    impl ModelClient for NoopModelClient {
        fn find_model(&self, id: &str) -> Option<ModelSpec> {
            Some(self.synthesize_model_spec(id))
        }
        fn synthesize_model_spec(&self, id: &str) -> ModelSpec {
            ModelSpec {
                id: id.to_string(),
                name: id.to_string(),
                provider: "test".to_string(),
                context_window: 128_000,
                tags: Vec::new(),
                billing_multiplier: 1.0,
                input_price_per_1k: 0.0,
                output_price_per_1k: 0.0,
                is_estimated: false,
            }
        }
        async fn sync_gateway_models(&self, _cfg: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
            Ok(Vec::new())
        }
        async fn stream_turn(
            &self,
            _req: ModelStreamRequest<'_>,
            _cancel: &mut watch::Receiver<bool>,
            _on_delta: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
        ) -> Result<StreamAttemptOutput, StreamAttemptError> {
            unreachable!()
        }
        async fn enhance_prompt(
            &self,
            _cfg: &GlobalConfig,
            _raw_prompt: &str,
            _skill: Option<&Skill>,
        ) -> AppResult<Option<String>> {
            Ok(None)
        }
    }

    #[tokio::test]
    async fn parallel_gather_emits_explicit_omission_notices_on_timeout() {
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
        let conv = store
            .create_conversation(Some("timeout test".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");
        let tmp_dir = std::env::temp_dir();
        let tmp_dir_str = tmp_dir.to_string_lossy().into_owned();
        let conv = store
            .update_conversation_workspace(&conv.id, Some(&tmp_dir_str), None, None)
            .expect("bind ws");
        let config = store.get_config().expect("cfg");
        let model_client = NoopModelClient;
        let model_spec = model_client.synthesize_model_spec("gpt-4.1");
        let browser = IdleBrowser;
        let ssh = SshManager::new(Arc::clone(&store), Arc::new(IdleSsh));
        let slow_mem: Arc<dyn MemoryStore> = Arc::new(SlowMemoryStore);
        let slow_ws = SlowWorkspaceHost;
        let (_tx, cancel_rx) = watch::channel(false);
        let prepared = PreparedRun {
            run_id: "run-timeout-test".to_string(),
            parent_run_id: None,
            role: None,
            conversation_id: conv.id.clone(),
            assistant_message_id: "msg-a".to_string(),
            model_id: "gpt-4.1".to_string(),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            cancel_rx: cancel_rx.clone(),
            enqueued_at: Instant::now(),
        };
        let user_node = MessageNode {
            id: "msg-u".to_string(),
            conversation_id: conv.id.clone(),
            parent_id: None,
            children_ids: Vec::new(),
            active_child_id: None,
            role: MessageRole::User,
            model: None,
            content: "Check project status and recalled facts".to_string(),
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: 10,
            attachments: Vec::new(),
            token_usage: None,
            created_at: String::new(),
        };
        let mounted = vec!["palace-slow".to_string()];
        let kw = HashSet::from(["palace-slow".to_string()]);
        let trace = RunTraceRecorder::new(store.as_ref(), &prepared.run_id, &prepared.conversation_id);
        let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let ev_clone = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev| {
            ev_clone.lock().unwrap().push(ev);
        });

        let bundle = gather_pre_request_context(
            GatherContextInput {
                store: store.as_ref(),
                model_client: &model_client,
                browser: &browser,
                ssh: &ssh,
                memory_store: Some(&slow_mem),
                embedder: None,
                workspace_host: Some(&slow_ws),
                config: &config,
                preset: None,
                conversation: &conv,
                prepared: &prepared,
                model_spec: &model_spec,
                base_system_prompt: "system",
                history_nodes: &[user_node],
                mounted_palace_ids: &mounted,
                keyword_only_palaces: &kw,
                stored_outputs_count: 0,
                context_window: 128_000,
                calibration_factor: 1.0,
                window_is_estimated: false,
                cancel_rx,
                trace: &trace,
                sink: sink.as_ref(),
            },
            PreRequestTimeouts {
                memory_recall: Duration::from_millis(25),
                workspace_context: Duration::from_millis(25),
                tool_probe: TOOL_PROBE_TIMEOUT,
                compaction_check: COMPACTION_CHECK_TIMEOUT,
            },
        )
        .await
        .expect("gather should complete with omission notices");

        assert!(bundle.recalled_memories.is_empty());
        assert!(bundle.project_context_block.is_none());
        assert_eq!(bundle.omission_notices.len(), 2);
        assert!(bundle.omission_notices.iter().all(|n| n.contains("这次没带上")));

        let emitted = events.lock().unwrap();
        let error_msgs: Vec<String> = emitted
            .iter()
            .filter_map(|e| match e {
                RunEvent::Error(p) if !p.terminal => Some(p.message.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(error_msgs.len(), 2);
        assert!(error_msgs.iter().all(|m| m.contains("这次没带上")));

        let traces = store
            .list_run_trace(Some("run-timeout-test"), None, 50)
            .expect("trace");
        assert!(traces.iter().any(|t| t.event == "memory_recall_timeout" && t.error_code.as_deref() == Some("RUN-061")));
        assert!(traces.iter().any(|t| t.event == "workspace_context_timeout" && t.error_code.as_deref() == Some("RUN-062")));
    }
}
