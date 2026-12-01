//! Round 3 v0.4.0 Phase 1B `app` layer tests:
//! - `AppContext::with_workspace_host` wiring & full `dispatch_workspace` command execution
//! - `Command::ExecuteTerminalCommand` enforcing 4-tier `PermissionMode`, `AskGate` + `AllowSessionPrefix`,
//!   `TerminalStreamChunk` broadcast, oversized `StoredOutput` offloading, and `terminal_history`
//! - `Command::RunDiagnose` exposing the 8th `ExternalCliHealthProbe`

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use app::AppContext;
use kernel::{
    AppResult, ApprovalDecision, Command, Conversation, DiagnoseReport, EventSink, ExternalCliTool,
    GitCheckpoint, HarnessEvent, HealthCheckStatus, PermissionMode, SandboxAvailability,
    TerminalExecRequest, TerminalExecResult, WorkspaceHost, WorkspaceStatus,
    DEFAULT_OFFLOAD_INLINE_CHARS,
};
use store::SqliteStore;
use tempfile::tempdir;

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct StubAppWorkspaceHost {
    output_len: usize,
}

impl WorkspaceHost for StubAppWorkspaceHost {
    fn inspect_workspace<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        root_path: &'life1 str,
        worktree_path: Option<&'life2 str>,
    ) -> BoxFut<'async_trait, AppResult<WorkspaceStatus>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let root = root_path.to_string();
        let wt = worktree_path.map(ToString::to_string);
        Box::pin(async move {
            Ok(WorkspaceStatus {
                root_path: root,
                worktree_path: wt,
                branch: Some("handoff-hardening".to_string()),
                is_git_repo: true,
                dirty_count: 1,
                changed_files: vec!["src/main.rs".to_string()],
                context_files: vec!["CLAUDE.md".to_string()],
                checkpoints: Vec::new(),
            })
        })
    }

    fn create_worktree<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        root_path: &'life1 str,
        branch_name: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<(String, String)>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let wt = format!("{root_path}/.worktrees/{branch_name}");
        let branch = branch_name.to_string();
        Box::pin(async move { Ok((wt, branch)) })
    }

    fn git_diff<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _cwd: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok("diff --git a/src/main.rs b/src/main.rs\n+hello\n".to_string()) })
    }

    fn create_checkpoint<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        conversation_id: &'life1 str,
        _cwd: &'life2 str,
        label: &'life3 str,
    ) -> BoxFut<'async_trait, AppResult<GitCheckpoint>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        Self: 'async_trait,
    {
        let conv = conversation_id.to_string();
        let lbl = label.to_string();
        Box::pin(async move {
            Ok(GitCheckpoint {
                id: "cp-app-1".to_string(),
                conversation_id: conv,
                label: lbl,
                snapshot_ref: "refs/noexp-checkpoints/cp-app-1".to_string(),
                files_changed: 2,
                created_at: "2026-12-01T08:00:00Z".to_string(),
            })
        })
    }

    fn rollback_checkpoint<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _cwd: &'life1 str,
        snapshot_ref: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let msg = format!("Restored snapshot {snapshot_ref}");
        Box::pin(async move { Ok(msg) })
    }

    fn exec_terminal<'life0, 'life1, 'async_trait>(
        &'life0 self,
        req: &'life1 TerminalExecRequest,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> BoxFut<'async_trait, AppResult<TerminalExecResult>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let output_len = self.output_len;
        let exec_id = req.exec_id.clone().unwrap_or_else(|| "term-app".to_string());
        let cwd = req.cwd.clone().unwrap_or_else(|| ".".to_string());
        let command = req.command.clone();
        Box::pin(async move {
            let stdout = if output_len > 0 {
                "z".repeat(output_len)
            } else {
                format!("ok: {command}")
            };
            if let Some(cb) = on_chunk {
                cb("stdout", &stdout[..stdout.len().min(24)]);
            }
            Ok(TerminalExecResult {
                exec_id,
                cwd,
                command,
                exit_code: 0,
                stdout,
                stderr: String::new(),
                offloaded_ref_id: None,
                duration_ms: 9,
            })
        })
    }

    fn sandbox_availability(&self) -> SandboxAvailability {
        SandboxAvailability::Available
    }

    fn cancel_terminal<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _exec_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(true) })
    }

    fn probe_cli_agents<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, AppResult<Vec<ExternalCliTool>>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            Ok(vec![
                ExternalCliTool {
                    name: "claude".to_string(),
                    binary_path: Some("/usr/local/bin/claude".to_string()),
                    version: Some("1.0.2".to_string()),
                    available: true,
                },
                ExternalCliTool {
                    name: "codex".to_string(),
                    binary_path: None,
                    version: None,
                    available: false,
                },
            ])
        })
    }
}

#[test]
fn app_dispatch_workspace_permissions_streaming_offload_and_diagnose_probe() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("workspace dir");
        let root_str = dir.path().to_string_lossy().to_string();
        let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite"));
        let ctx = Arc::new(
            AppContext::from_store(store).with_workspace_host(Arc::new(StubAppWorkspaceHost {
                output_len: DEFAULT_OFFLOAD_INLINE_CHARS + 256,
            })),
        );
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Workspace Dispatch".to_string()),
                    active_model: None,
                    preset_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conversation"),
        )
        .expect("parse conv");

        // 1. Bind workspace & inspect
        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(root_str.clone()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind workspace");

        let status: WorkspaceStatus = serde_json::from_value(
            ctx.dispatch(
                Command::GetWorkspaceStatus {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get workspace status"),
        )
        .expect("parse status");
        assert!(status.is_git_repo);
        assert_eq!(status.context_files, vec!["CLAUDE.md".to_string()]);

        // 2. Git diff + checkpoint + rollback
        let diff: String = serde_json::from_value(
            ctx.dispatch(
                Command::GetGitDiff {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("git diff"),
        )
        .expect("parse diff");
        assert!(diff.contains("+hello"));

        let cp: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "before-edit".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create checkpoint"),
        )
        .expect("parse checkpoint");
        assert_eq!(cp.label, "before-edit");

        let rb: String = serde_json::from_value(
            ctx.dispatch(
                Command::RollbackCheckpoint {
                    conversation_id: conv.id.clone(),
                    checkpoint_id: cp.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("rollback checkpoint"),
        )
        .expect("parse rollback");
        assert!(rb.contains("refs/noexp-checkpoints/cp-app-1"));

        // 3. Plan mode blocks non-readonly command immediately with PRM-012
        ctx.dispatch(
            Command::SetConversationPermission {
                conversation_id: conv.id.clone(),
                mode: PermissionMode::Plan,
            },
            Arc::clone(&sink),
        )
        .await
        .expect("set Plan mode");

        let plan_err = ctx
            .dispatch(
                Command::ExecuteTerminalCommand {
                    req: TerminalExecRequest {
                        exec_id: None,
                        conversation_id: Some(conv.id.clone()),
                        cwd: None,
                        command: "cargo test".to_string(),
                        timeout_secs: Some(30),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("Plan mode must block cargo test");
        assert_eq!(plan_err.code(), "PRM-012");

        // 4. Supervised mode triggers AskGate -> AllowSessionPrefix -> second command auto-passes
        ctx.dispatch(
            Command::SetConversationPermission {
                conversation_id: conv.id.clone(),
                mode: PermissionMode::Supervised,
            },
            Arc::clone(&sink),
        )
        .await
        .expect("set Supervised mode");

        let mut rx = ctx.subscribe_events_from(None).rx;
        let ctx_for_resolver = Arc::clone(&ctx);
        let sink_for_resolver = Arc::clone(&sink);
        let resolver = tokio::spawn(async move {
            loop {
                let pending = ctx_for_resolver.approval_gate.list_pending();
                if let Some(req) = pending.first() {
                    ctx_for_resolver
                        .dispatch(
                            Command::ResolveApproval {
                                request_id: req.request_id.clone(),
                                approved: true,
                                note: None,
                                decision: Some(ApprovalDecision::AllowSessionPrefix {
                                    prefix: "cargo test:*".to_string(),
                                }),
                            },
                            Arc::clone(&sink_for_resolver),
                        )
                        .await
                        .expect("resolve with AllowSessionPrefix");
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });

        let exec1: TerminalExecResult = serde_json::from_value(
            ctx.dispatch(
                Command::ExecuteTerminalCommand {
                    req: TerminalExecRequest {
                        exec_id: Some("term-custom-1".to_string()),
                        conversation_id: Some(conv.id.clone()),
                        cwd: None,
                        command: "cargo test -p core".to_string(),
                        timeout_secs: Some(30),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("first supervised terminal exec approved"),
        )
        .expect("parse exec1");
        resolver.await.expect("resolver joined");
        assert_eq!(exec1.exec_id, "term-custom-1");
        assert!(exec1.offloaded_ref_id.is_some());

        // Second matching command passes immediately without AskGate
        let exec2: TerminalExecResult = serde_json::from_value(
            ctx.dispatch(
                Command::ExecuteTerminalCommand {
                    req: TerminalExecRequest {
                        exec_id: None,
                        conversation_id: Some(conv.id.clone()),
                        cwd: None,
                        command: "cargo test -p app".to_string(),
                        timeout_secs: Some(30),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("second command auto-allowed by session prefix"),
        )
        .expect("parse exec2");
        assert_eq!(exec2.exit_code, 0);

        // Verify TerminalStreamChunk was broadcast
        let mut saw_stream_chunk = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev.event, HarnessEvent::TerminalStreamChunk(_)) {
                saw_stream_chunk = true;
            }
        }
        assert!(saw_stream_chunk, "must broadcast TerminalStreamChunk");

        // 5. External CLI list + 8th HealthProbe in Diagnose
        let tools: Vec<ExternalCliTool> = serde_json::from_value(
            ctx.dispatch(Command::ProbeExternalClis, Arc::clone(&sink))
                .await
                .expect("probe cli tools"),
        )
        .expect("parse cli tools");
        assert_eq!(tools.len(), 2);
        assert!(tools[0].available);

        let report: DiagnoseReport = serde_json::from_value(
            ctx.dispatch(Command::RunDiagnose, Arc::clone(&sink))
                .await
                .expect("diagnose"),
        )
        .expect("parse diagnose report");
        let cli_probe = report
            .items
            .iter()
            .find(|c| c.subsystem == "external_cli")
            .expect("external_cli health probe must be registered");
        assert_eq!(cli_probe.status, HealthCheckStatus::Ok);
        assert!(cli_probe.message.contains("claude"));
    });
}
