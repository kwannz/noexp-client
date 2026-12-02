use super::*;
use kernel::ModelSpec;
use std::sync::Mutex;

use async_trait::async_trait;
use kernel::{
    BrowserAction, BrowserExecResult, BrowserSpaceState, MemoryEntry, MemorySearchHit, MessageRole,
    ModelStreamRequest, RunEvent, SshConfigAlias, SshDriver, SshHostConfig, SshHostState,
    SshRawOutput, StreamAttemptError, StreamAttemptOutput,
};
use store::SqliteStore;

struct SlowMemoryStore;

#[async_trait]
impl MemoryStore for SlowMemoryStore {
    async fn delete_auto_for_conversation(
        &self,
        _conversation_id: &str,
    ) -> kernel::AppResult<usize> {
        unreachable!("delete_auto_for_conversation is outside this test")
    }
    async fn export_entries(
        &self,
        _palace_id: &str,
    ) -> kernel::AppResult<Vec<kernel::MemoryEntry>> {
        unreachable!("export_entries is outside this test")
    }
    async fn import_entries(
        &self,
        _palace_id: &str,
        _entries: &[kernel::MemoryEntry],
    ) -> kernel::AppResult<usize> {
        unreachable!("import_entries is outside this test")
    }
    async fn rebuild_index(&self, _palace_id: &str) -> kernel::AppResult<usize> {
        unreachable!("rebuild_index is outside this test")
    }
    async fn save(&self, _entry: &MemoryEntry) -> AppResult<MemoryEntry> {
        unreachable!()
    }
    async fn search(
        &self,
        _palace_id: &str,
        _query: &str,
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

struct IdleBrowser;

#[async_trait]
impl BrowserDriver for IdleBrowser {
    async fn allocate_space_with_profile(
        &self,
        _conversation_id: Option<String>,
        _profile_id: Option<String>,
    ) -> kernel::AppResult<kernel::BrowserSpaceState> {
        unreachable!("allocate_space_with_profile is outside this test")
    }
    async fn execute_compound_actions_on_page(
        &self,
        _space_id: &str,
        _page_label: Option<&str>,
        _actions: &[kernel::BrowserAction],
        _task_done_cleanup: bool,
        _capture_screenshot: bool,
    ) -> kernel::AppResult<kernel::BrowserExecResult> {
        unreachable!("execute_compound_actions_on_page is outside this test")
    }
    async fn allocate_page(&self, _space_id: &str) -> kernel::AppResult<String> {
        unreachable!("allocate_page is outside this test")
    }
    async fn close_page(&self, _space_id: &str, _page_label: &str) -> kernel::AppResult<bool> {
        unreachable!("close_page is outside this test")
    }
    async fn set_space_status(
        &self,
        _space_id: &str,
        _status: kernel::BrowserSpaceStatus,
    ) -> kernel::AppResult<()> {
        unreachable!("set_space_status is outside this test")
    }
    async fn list_profiles(&self) -> kernel::AppResult<Vec<kernel::BrowserProfileInfo>> {
        unreachable!("list_profiles is outside this test")
    }
    async fn hand_off_space(
        &self,
        _space_id: &str,
        _reason: &str,
    ) -> kernel::AppResult<kernel::BrowserHandOffInfo> {
        unreachable!("hand_off_space is outside this test")
    }
    async fn take_over_space(
        &self,
        _space_id: &str,
    ) -> kernel::AppResult<kernel::BrowserSpaceState> {
        unreachable!("take_over_space is outside this test")
    }
    async fn pick_element(&self, _space_id: &str) -> kernel::AppResult<serde_json::Value> {
        unreachable!("pick_element is outside this test")
    }
    async fn cancel_active(&self, _space_id: &str) -> kernel::AppResult<bool> {
        unreachable!("cancel_active is outside this test")
    }
    async fn health_check(&self) -> kernel::AppResult<String> {
        unreachable!("health_check is outside this test")
    }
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
    async fn forward_port(
        &self,
        _host: &kernel::SshHostConfig,
        _local_port: u16,
        _remote_port: u16,
    ) -> kernel::AppResult<kernel::SshPortForward> {
        unreachable!("forward_port is outside this test")
    }
    async fn cancel_forward(
        &self,
        _host: &kernel::SshHostConfig,
        _local_port: u16,
        _remote_port: u16,
    ) -> kernel::AppResult<bool> {
        unreachable!("cancel_forward is outside this test")
    }
    async fn host_key_target(
        &self,
        _alias: &str,
    ) -> kernel::AppResult<(String, u16, std::path::PathBuf)> {
        unreachable!("host_key_target is outside this test")
    }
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
    async fn model_spec(
        &self,
        _config: &GlobalConfig,
        _model_id: &str,
        _refresh: bool,
    ) -> AppResult<ModelSpec> {
        Ok(crate::tests::loopback_model_spec().await)
    }
    async fn sync_gateway_models(&self, _config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        unreachable!()
    }
    async fn stream_turn(
        &self,
        _req: ModelStreamRequest<'_>,
        _cancel: &mut watch::Receiver<bool>,
        _on_delta: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        unreachable!()
    }
}

#[tokio::test]
async fn parallel_gather_emits_explicit_omission_notices_on_timeout() {
    let sqlite = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let store: Arc<dyn Store> = sqlite.clone();
    let conv = sqlite
        .create_conversation(
            Some("timeout test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.to_string()),
            None,
        )
        .expect("conv");
    // A real repository inspected by the real host; a zero workspace budget makes the
    // timeout branch fire as soon as `inspect_workspace` first waits on `git`.
    let repo = tempfile::tempdir().expect("repo dir");
    std::fs::write(repo.path().join("README.md"), "repo\n").expect("write README");
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.email=test@noexp.local",
            "-c",
            "user.name=noexp-test",
            "-c",
            "commit.gpgsign=false",
            "add",
            ".",
        ][..],
        &[
            "-c",
            "user.email=test@noexp.local",
            "-c",
            "user.name=noexp-test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "initial",
        ][..],
    ] {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(repo.path())
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed");
    }
    let tmp_dir_str = repo.path().to_string_lossy().into_owned();
    let conv = sqlite
        .update_conversation_workspace(&conv.id, Some(&tmp_dir_str), None, None)
        .expect("bind ws");
    let config = store.get_config().expect("cfg");
    let model_client = NoopModelClient;
    let browser = IdleBrowser;
    let ssh = SshManager::new(Arc::clone(&store), Arc::new(IdleSsh));
    let slow_mem: Arc<dyn MemoryStore> = Arc::new(SlowMemoryStore);
    let workspace_host = drivers::workspace_git::LocalWorkspaceHost::new();
    let (_tx, cancel_rx) = watch::channel(false);
    let prepared = PreparedRun {
        run_id: "run-timeout-test".to_string(),
        parent_run_id: None,
        role: None,
        conversation_id: conv.id.clone(),
        assistant_message_id: "msg-a".to_string(),
        model_id: kernel::DEFAULT_MODEL_ID.to_string(),
        skill_id: None,
        enable_thinking: false,
        reasoning_effort: kernel::ReasoningEffort::Default,
        enable_browser: false,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
        should_refine_title: false,
        cancel_rx: cancel_rx.clone(),
        pending_user_inputs: Vec::new(),
        bot_turn: None,
        directory_wait: std::time::Duration::ZERO,
        enqueued_at: Instant::now(),
        context_epoch: None,
    };
    let user_node = MessageNode {
        id: "msg-u".to_string(),
        conversation_id: conv.id.clone(),
        parent_id: None,
        children_ids: Vec::new(),
        active_child_id: None,
        role: MessageRole::User,
        model: None,
        bot_id: None,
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
            workspace_host: Some(&workspace_host),
            config: &config,
            preset: None,
            conversation: &conv,
            prepared: &prepared,
            base_system_prompt: "system",
            history_nodes: &[user_node],
            unsent: &crate::context::UnsentRunItems::default(),
            mounted_palace_ids: &mounted,
            stored_outputs_count: 0,
            context_window: 128_000,
            window_is_estimated: false,
            cancel_rx,
            trace: &trace,
            sink: sink.as_ref(),
        },
        PreRequestTimeouts {
            memory_recall: Duration::from_millis(25),
            workspace_context: Duration::ZERO,
            tool_probe: TOOL_PROBE_TIMEOUT,
            compaction_check: COMPACTION_CHECK_TIMEOUT,
        },
    )
    .await
    .expect("gather should complete with omission notices");

    assert!(bundle.recalled_memories.is_empty());
    assert!(bundle.project_context_block.is_none());
    assert_eq!(bundle.omission_notices.len(), 2);
    assert!(bundle
        .omission_notices
        .iter()
        .all(|n| n.contains("这次没带上")));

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
    assert!(traces
        .iter()
        .any(|t| t.event == "memory_recall_timeout" && t.error_code.as_deref() == Some("RUN-061")));
    assert!(traces
        .iter()
        .any(|t| t.event == "workspace_context_timeout"
            && t.error_code.as_deref() == Some("RUN-062")));
}
