use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kernel::{
    AppError, BrowserAction, BrowserDriver, BrowserExecResult, BrowserSpaceState,
    BrowserSpaceStatus, EventSink, RunEvent, SshDriver, SshHostConfig, SshHostState, SshRawOutput,
    ToolCallRequest,
};
use store::SqliteStore;
use tokio::sync::watch;

use crate::guard::AskGate;
use crate::tools::SshManager;

use super::*;

struct SlowBrowserDriver;

#[async_trait]
impl BrowserDriver for SlowBrowserDriver {
    async fn is_available(&self) -> bool {
        unreachable!("is_available is outside this test")
    }
    async fn allocate_space_with_profile(
        &self,
        conversation_id: Option<String>,
        _profile_id: Option<String>,
    ) -> kernel::AppResult<kernel::BrowserSpaceState> {
        self.allocate_space(conversation_id).await
    }
    async fn execute_compound_actions_on_page(
        &self,
        space_id: &str,
        _page_label: Option<&str>,
        actions: &[kernel::BrowserAction],
        task_done_cleanup: bool,
        _capture_screenshot: bool,
    ) -> kernel::AppResult<kernel::BrowserExecResult> {
        self.execute_compound_actions(space_id, actions, task_done_cleanup)
            .await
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
        Ok(())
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
        Ok(false)
    }
    async fn health_check(&self) -> kernel::AppResult<String> {
        unreachable!("health_check is outside this test")
    }
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        Ok(BrowserSpaceState {
            space_id: "space-slow".to_string(),
            conversation_id,
            url: "https://example.com".to_string(),
            title: "Slow".to_string(),
            status: BrowserSpaceStatus::Idle,
            last_snapshot_summary: None,
            screenshot_base64: None,
            notice: None,
            updated_at: String::new(),
        })
    }

    async fn release_space(&self, _space_id: &str) -> Result<bool, AppError> {
        Ok(true)
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        Ok(Vec::new())
    }

    async fn execute_compound_actions(
        &self,
        _space_id: &str,
        _actions: &[BrowserAction],
        _task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        tokio::time::sleep(Duration::from_secs(30)).await;
        unreachable!("slow browser call must be cancelled before completing");
    }
}

struct IdleSshDriver;

#[async_trait]
impl SshDriver for IdleSshDriver {
    fn list_config_aliases(&self) -> kernel::AppResult<Vec<kernel::SshConfigAlias>> {
        unreachable!("list_config_aliases is outside this test")
    }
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
        _cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput> {
        Ok(SshRawOutput {
            exit_code: 0,
            stdout: String::new(),
            stderr: String::new(),
            duration_ms: 0,
        })
    }
}

#[tokio::test]
async fn r03_cancelling_in_flight_browser_tool_returns_within_one_second() {
    let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
    let conv = store
        .create_conversation(
            Some("Cancel Test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.to_string()),
            None,
        )
        .expect("create conv");
    store
        .grant_site_permission(&conv.id, "https://example.com")
        .expect("grant site perm");
    let browser = SlowBrowserDriver;
    let approvals = AskGate::new();
    let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        cancel_tx.send(true).expect("send cancel");
    });

    let started = Instant::now();
    let empty_palaces: Vec<String> = Vec::new();
    let mut ctx = ToolExecContext {
        store: store.as_ref(),
        browser: &browser,
        computer: None,
        approvals: &approvals,
        ssh: &ssh,
        memory_store: None,
        plugin_host: None,
        plugin_snapshot: None,
        plugin_guard_policy: None,
        mounted_palace_ids: &empty_palaces,
        tainted_by_untrusted: false,
        untrusted_sources: &[],
        run_id: "run-cancel-tool",
        conversation_id: &conv.id,
        message_id: "msg-1",
        browser_space_override: None,
        browser_page_label: None,
        cancel_rx: &mut cancel_rx,
    };
    let tc = ToolCallRequest {
        id: "tc-1".to_string(),
        name: "ego_browser_run".to_string(),
        arguments: r#"{"actions":[{"type":"navigate","url":"https://example.com"}]}"#.to_string(),
    };

    let outcome = ctx
        .execute_agent_tool(&tc, sink.as_ref())
        .await
        .expect("cancel must return Ok(Cancelled)");
    let elapsed = started.elapsed();
    assert!(matches!(outcome, ToolExecOutcome::Cancelled(_)));
    assert!(
        elapsed < Duration::from_secs(1),
        "R-03: browser tool cancellation took {:?} (must be < 1s)",
        elapsed
    );
}

#[tokio::test]
async fn s06_ssh_tool_rejects_model_supplied_alias_or_extra_ssh_options() {
    let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
    let browser = SlowBrowserDriver;
    let approvals = AskGate::new();
    let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
    let (_cancel_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let empty_palaces: Vec<String> = Vec::new();
    let mut ctx = ToolExecContext {
        store: store.as_ref(),
        browser: &browser,
        computer: None,
        approvals: &approvals,
        ssh: &ssh,
        memory_store: None,
        plugin_host: None,
        plugin_snapshot: None,
        plugin_guard_policy: None,
        mounted_palace_ids: &empty_palaces,
        tainted_by_untrusted: false,
        untrusted_sources: &[],
        run_id: "run-ssh-guard",
        conversation_id: "conv-1",
        message_id: "msg-1",
        browser_space_override: None,
        browser_page_label: None,
        cancel_rx: &mut cancel_rx,
    };
    let tc = ToolCallRequest {
        id: "tc-bad".to_string(),
        name: "ssh_exec".to_string(),
        arguments: r#"{"profile_id":"h1","command":"uptime","alias":"evil","ssh_options":["-oProxyCommand=id"]}"#
            .to_string(),
    };
    let err = match ctx.execute_agent_tool(&tc, sink.as_ref()).await {
        Ok(_) => panic!("model-supplied alias/options must be rejected"),
        Err(err) => err,
    };
    assert!(matches!(err, AppError::InvalidInput(_)));
}

#[tokio::test]
async fn p1_fetch_ref_rejects_cross_conversation_read_with_sto_404() {
    let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
    let conv_a = store
        .create_conversation(Some("Owner A".to_string()), None, None)
        .expect("conv A");
    let conv_b = store
        .create_conversation(Some("Intruder B".to_string()), None, None)
        .expect("conv B");
    store
        .save_stored_output_for_conversation(
            Some(&conv_a.id),
            &StoredOutput {
                ref_id: "ref_secret_owner_a".to_string(),
                source: "workspace_terminal_exec".to_string(),
                preview: "secret preview".to_string(),
                content: "OWNER-A-SECRET-5512".to_string(),
                total_chars: 19,
                created_at: "2026-12-01T00:00:00Z".to_string(),
            },
        )
        .expect("seed owner A stored output");

    let browser = SlowBrowserDriver;
    let approvals = AskGate::new();
    let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
    let (_cancel_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let empty_palaces: Vec<String> = Vec::new();

    let tc = ToolCallRequest {
        id: "tc-p1".to_string(),
        name: "fetch_ref".to_string(),
        arguments: r#"{"ref_id":"ref_secret_owner_a"}"#.to_string(),
    };

    // 1. Conversation B MUST be rejected with STO-404 (NotFound) and zero content leak
    let mut ctx_b = ToolExecContext {
        store: store.as_ref(),
        browser: &browser,
        computer: None,
        approvals: &approvals,
        ssh: &ssh,
        memory_store: None,
        plugin_host: None,
        plugin_snapshot: None,
        plugin_guard_policy: None,
        mounted_palace_ids: &empty_palaces,
        tainted_by_untrusted: false,
        untrusted_sources: &[],
        run_id: "run-b",
        conversation_id: &conv_b.id,
        message_id: "msg-b",
        browser_space_override: None,
        browser_page_label: None,
        cancel_rx: &mut cancel_rx,
    };
    let err_b = match ctx_b.execute_agent_tool(&tc, sink.as_ref()).await {
        Ok(_) => panic!("cross-conversation fetch_ref must be rejected"),
        Err(err) => err,
    };
    assert_eq!(err_b.code(), "STO-404");
    assert!(!err_b.to_string().contains("OWNER-A-SECRET"));

    // 2. Owner conversation A MUST succeed
    let mut ctx_a = ToolExecContext {
        store: store.as_ref(),
        browser: &browser,
        computer: None,
        approvals: &approvals,
        ssh: &ssh,
        memory_store: None,
        plugin_host: None,
        plugin_snapshot: None,
        plugin_guard_policy: None,
        mounted_palace_ids: &empty_palaces,
        tainted_by_untrusted: false,
        untrusted_sources: &[],
        run_id: "run-a",
        conversation_id: &conv_a.id,
        message_id: "msg-a",
        browser_space_override: None,
        browser_page_label: None,
        cancel_rx: &mut cancel_rx,
    };
    let out_a = ctx_a
        .execute_agent_tool(&tc, sink.as_ref())
        .await
        .expect("owner fetch_ref must succeed");
    match out_a {
        ToolExecOutcome::Output(json_str) => assert!(json_str.contains("OWNER-A-SECRET-5512")),
        ToolExecOutcome::Cancelled(_)
        | ToolExecOutcome::HandedOff(_)
        | ToolExecOutcome::PlanSubmitted(_)
        | ToolExecOutcome::Screenshot { .. }
        | ToolExecOutcome::CapabilityGranted { .. } => {
            panic!("expected ToolExecOutcome::Output for owner fetch_ref")
        }
    }
}
