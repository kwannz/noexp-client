//! 职责：`crates/app` 集成测试用例模块 `workspace_dispatch`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Round 3 v0.4.0 Phase 1B `app` layer tests:
//! - `AppContext::with_workspace_host` wiring & full `dispatch_workspace` command execution
//! - `Command::ExecuteTerminalCommand` enforcing 4-tier `PermissionMode`, `AskGate` + `AllowSessionPrefix`,
//!   `TerminalStreamChunk` broadcast, oversized `StoredOutput` offloading, and `terminal_history`
//! - `Command::RunDiagnose` across all 7 real subsystem probes (no decorative external CLI probe)

use std::path::Path;
use std::sync::Arc;

use app::diagnose::DiagnoseReport;
use app::AppContext;
use app::Command;
use drivers::workspace_git::LocalWorkspaceHost;
use kernel::{
    AskDecision, Conversation, EventSink, GitCheckpoint, PermissionMode, RunEvent,
    TerminalExecRequest, TerminalExecResult, WorkspaceStatus, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};
use tempfile::tempdir;

fn git(root: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed");
}

/// A real repository: `CLAUDE.md`, `src/main.rs` and `big.txt` (larger than the inline output
/// limit) committed on the first commit.
fn init_repo(root: &Path) {
    std::fs::write(root.join("CLAUDE.md"), "# Rules\n").expect("write CLAUDE.md");
    std::fs::create_dir(root.join("src")).expect("src dir");
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("write main.rs");
    std::fs::write(
        root.join("big.txt"),
        "z".repeat(DEFAULT_STORED_OUTPUT_INLINE_CHARS + 256),
    )
    .expect("write big.txt");
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@noexp.local"]);
    git(root, &["config", "user.name", "noexp-test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "initial"]);
}

#[test]
fn app_dispatch_workspace_permissions_streaming_offload_and_diagnose_probe() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("workspace dir");
        let data_dir = tempdir().expect("data dir");
        init_repo(dir.path());
        let root_str = dir.path().to_string_lossy().to_string();
        let ctx = Arc::new(
            AppContext::open_in_memory()
                .expect("in-memory AppContext")
                .with_workspace_host(Arc::new(LocalWorkspaceHost::with_data_dir(
                    data_dir.path().to_path_buf(),
                ))),
        );
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Workspace Dispatch".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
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

        // 2. Git diff + checkpoint + rollback on the real repository
        std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\nhello\n")
            .expect("edit main.rs");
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
        std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\nlater edit\n")
            .expect("edit after checkpoint");

        let _restored: String = serde_json::from_value(
            ctx.dispatch(
                Command::RollbackCheckpoint {
                    conversation_id: conv.id.clone(),
                    checkpoint_id: cp.id.clone(),
                    truncate_conversation: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("rollback checkpoint"),
        )
        .expect("parse rollback");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("src/main.rs")).expect("read main.rs"),
            "fn main() {}\nhello\n",
            "rollback restores the checkpointed file"
        );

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
                        command: "git cat-file -p HEAD:big.txt".to_string(),
                        timeout_secs: Some(30),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("Plan mode must block a command outside the read-only set");
        assert_eq!(plan_err.code(), "PRM-012");

        // 4. Supervised mode triggers AskGate -> AllowSessionPrefix -> second command auto-passes
        ctx.dispatch(
            Command::SetConversationPermission {
                conversation_id: conv.id.clone(),
                mode: PermissionMode::Collaborate,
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
                            Command::ResolveAsk {
                                request_id: req.request_id.clone(),
                                approved: true,
                                note: None,
                                decision: Some(AskDecision::AllowSessionPrefix {
                                    prefix: "git cat-file:*".to_string(),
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
                        command: "git cat-file -p HEAD:big.txt".to_string(),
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
        assert_eq!(exec1.exit_code, 0, "stderr: {}", exec1.stderr);
        assert!(
            exec1.stored_output_id.is_some(),
            "output above the inline limit is offloaded"
        );

        // Second matching command passes immediately without AskGate
        let exec2: TerminalExecResult = serde_json::from_value(
            ctx.dispatch(
                Command::ExecuteTerminalCommand {
                    req: TerminalExecRequest {
                        exec_id: None,
                        conversation_id: Some(conv.id.clone()),
                        cwd: None,
                        command: "git cat-file -t HEAD".to_string(),
                        timeout_secs: Some(30),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("second command auto-allowed by session prefix"),
        )
        .expect("parse exec2");
        assert_eq!(exec2.exit_code, 0, "stderr: {}", exec2.stderr);
        assert_eq!(exec2.stdout.trim(), "commit");

        // Verify TerminalStreamChunk was broadcast
        let mut saw_stream_chunk = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev.event, RunEvent::TerminalStreamChunk(_)) {
                saw_stream_chunk = true;
            }
        }
        assert!(saw_stream_chunk, "must broadcast TerminalStreamChunk");

        // 5. RunDiagnose reports the 7 real subsystem probes (no decorative external_cli probe, U20)
        let report: DiagnoseReport = serde_json::from_value(
            ctx.dispatch(Command::RunDiagnose, Arc::clone(&sink))
                .await
                .expect("diagnose"),
        )
        .expect("parse diagnose report");
        assert_eq!(report.items.len(), 7);
        assert!(
            !report.items.iter().any(|c| c.subsystem == "external_cli"),
            "decorative external_cli probe must be removed (U20)"
        );
    });
}
