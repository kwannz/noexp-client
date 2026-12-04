//! 职责：验证 M5 三档权限模式（`Plan`/`Collaborate`/`Yolo`）前置约束、U8 固定基线 `Ask` 与 M6 `@role` 直接委派合成流程。
//! 边界与依赖：位于 `crates/app/tests`，使用真实 `AppContext`、SQLite、Git Worktree 与 `PiRuntime` 回环网关。
//! 核心不变量/约束：进入 `Yolo` 必须满足独立 Git Worktree 四项前置条件；`@role` 直接委派跳过首轮主模型工具调用并在验收后单次无工具合成。

use std::path::Path;
use std::process::Command as StdCommand;
use std::sync::Arc;
use std::time::Duration;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{
    DirectDelegation, EventSink, GlobalConfig, PermissionMode, RuleLayer, RunEvent, RunPhase,
    SendMessageRequest, DEFAULT_MODEL_ID,
};
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::Notify;

fn text(id: &str, content: &str) -> String {
    responses::completed(id, responses::message(content))
}

async fn gateway_context(dir: &Path) -> (app::AppContext, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback gateway");
    let ctx = support::context(
        dir,
        listener.local_addr().expect("gateway address"),
        "local-fixture-only",
    );
    (ctx, listener)
}

fn git_cmd(dir: &Path, args: &[&str]) {
    let status = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "noexp-test")
        .env("GIT_AUTHOR_EMAIL", "test@noexp.local")
        .env("GIT_COMMITTER_NAME", "noexp-test")
        .env("GIT_COMMITTER_EMAIL", "test@noexp.local")
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

fn init_test_git_repo(dir: &Path) {
    git_cmd(dir, &["init", "-q"]);
    std::fs::write(dir.join("README.md"), "# card6 test\n").expect("write readme");
    git_cmd(dir, &["add", "."]);
    git_cmd(dir, &["commit", "-q", "-m", "initial commit"]);
}

#[test]
fn card6_1_modes_u8_and_yolo_preconditions() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let collab_sup: PermissionMode =
            serde_json::from_str("\"supervised\"").expect("supervised alias");
        let collab_ae: PermissionMode =
            serde_json::from_str("\"auto_edit\"").expect("auto_edit alias");
        let yolo_auto: PermissionMode = serde_json::from_str("\"auto\"").expect("auto alias");
        assert_eq!(collab_sup, PermissionMode::Collaborate);
        assert_eq!(collab_ae, PermissionMode::Collaborate);
        assert_eq!(yolo_auto, PermissionMode::Yolo);
        assert_eq!(PermissionMode::default(), PermissionMode::Yolo);

        let tmp = tempdir().expect("tmp");
        let cfg = GlobalConfig::default();
        let v_plan = evaluate_workspace_action(
            tmp.path(),
            PermissionMode::Plan,
            &cfg,
            &[],
            WorkspaceAction::ExecCommand {
                command: "rm -rf ./victim",
            },
        );
        assert!(matches!(
            v_plan,
            PermissionVerdict::Deny {
                code: "GRD-033",
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
        for mode in [PermissionMode::Collaborate, PermissionMode::Yolo] {
            let v = evaluate_workspace_action(
                tmp.path(),
                mode,
                &cfg,
                &[],
                WorkspaceAction::ExecCommand {
                    command: "rm -rf ./victim",
                },
            );
            assert!(
                matches!(
                    v,
                    PermissionVerdict::Ask {
                        rule_layer: RuleLayer::Fixed,
                        suggested_prefix: None,
                        ..
                    }
                ),
                "U8: fixed baseline in {mode:?} must be Ask (RuleLayer::Fixed), got {v:?}"
            );
        }

        let data_dir = tempdir().expect("data dir");
        let (ctx, _gateway) = gateway_context(data_dir.path()).await;
        let conv = ctx
            .create_conversation(Some("YOLO Preconditions".to_string()), None, None)
            .expect("create conv");

        let err_unbound = ctx
            .set_conversation_permission(&conv.id, PermissionMode::Yolo)
            .await
            .expect_err("YOLO must refuse unbound workspace");
        assert_eq!(err_unbound.code(), "PRM-020");

        let non_git = tmp.path().join("plain_dir");
        std::fs::create_dir_all(&non_git).expect("plain_dir");
        ctx.bind_workspace(&conv.id, Some(non_git.to_str().expect("utf8")))
            .expect("bind non-git");
        let err_nongit = ctx
            .set_conversation_permission(&conv.id, PermissionMode::Yolo)
            .await
            .expect_err("YOLO must refuse non-git workspace");
        assert_eq!(err_nongit.code(), "PRM-020");

        let repo_dir = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_dir).expect("repo_dir");
        init_test_git_repo(&repo_dir);
        ctx.bind_workspace(&conv.id, Some(repo_dir.to_str().expect("utf8")))
            .expect("bind repo");
        let err_no_wt = ctx
            .set_conversation_permission(&conv.id, PermissionMode::Yolo)
            .await
            .expect_err("YOLO must refuse main repo without dedicated worktree");
        assert_eq!(err_no_wt.code(), "PRM-020");

        ctx.create_git_worktree(&conv.id, "yolo-precond-wt")
            .await
            .expect("create worktree");
        let updated = ctx
            .set_conversation_permission(&conv.id, PermissionMode::Yolo)
            .await
            .expect("YOLO should succeed once all 4 preconditions met");
        assert_eq!(updated.permission_mode, PermissionMode::Yolo);
        let cps = ctx
            .store
            .list_git_checkpoints(&conv.id)
            .expect("list checkpoints");
        assert!(
            !cps.is_empty(),
            "entering YOLO must create a git checkpoint"
        );
    });
}

#[test]
fn card6_3_direct_delegations_bypasses_initial_main_model_and_synthesizes() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let tmp = tempdir().expect("tmp");
        let ws = tmp.path().join("repo");
        std::fs::create_dir_all(&ws).expect("mkdir ws");
        init_test_git_repo(&ws);
        std::fs::write(ws.join("notes.txt"), "card6 direct delegation target\n").expect("notes");

        let (ctx, listener) = gateway_context(&tmp.path().join("data")).await;
        let (captured, server) = responses::scripted(
            listener,
            vec![
                responses::tool_call("tc_r_read", "read", r#"{"path":"notes.txt"}"#),
                text(
                    "resp_worker",
                    r#"{"status":"completed","summary":"Verified notes.txt contains card6 direct delegation target.","evidence":[],"unverified":[],"blockers":[]}"#,
                ),
                text(
                    "resp_verifier",
                    r#"{"passed":true,"criteria":[{"text":"verified notes","result":"met","checked":"read notes.txt"}],"rework":""}"#,
                ),
                text(
                    "resp_synthesis",
                    "Final synthesis: Researcher verified notes.txt.",
                ),
            ],
        );

        let conv = ctx
            .create_conversation(
                Some("Direct Delegation".to_string()),
                Some(DEFAULT_MODEL_ID.to_string()),
                None,
            )
            .expect("conv");
        ctx.bind_workspace(&conv.id, Some(ws.to_str().expect("ws utf8")))
            .expect("bind");

        let done = Arc::new(Notify::new());
        let done_c = Arc::clone(&done);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::Phase(p) = ev {
                if matches!(p.phase, RunPhase::Completed | RunPhase::Failed) {
                    done_c.notify_one();
                }
            }
        });

        let started = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "@研究员 Check notes.txt".to_string(),
                    model: Some(DEFAULT_MODEL_ID.to_string()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None,
                    direct_delegations: vec![DirectDelegation {
                        role_id: "researcher".to_string(),
                        task: "Check notes.txt".to_string(),
                    }],
                    preload_skills: Vec::new(),
                },
                sink,
            )
            .expect("send direct delegation");

        tokio::time::timeout(Duration::from_secs(30), done.notified())
            .await
            .expect("direct delegation finishes");
        server.await.expect("server join");

        let reqs = captured.lock().expect("lock captured");
        assert_eq!(
            reqs.len(),
            4,
            "expected worker(2) + verifier(1) + synthesis(1) = 4 calls"
        );
        let req0_sys = reqs[0]["instructions"].as_str().unwrap_or("");
        assert!(
            req0_sys.to_ascii_lowercase().contains("researcher"),
            "Req 0 must be Researcher sub-run (initial main-model call bypassed), got: {req0_sys}"
        );
        let req3_tools = reqs[3].get("tools").and_then(|v| v.as_array());
        assert!(
            req3_tools.map_or(true, Vec::is_empty),
            "Synthesis turn must invoke main model ONCE without tools"
        );

        let asst = ctx
            .store
            .get_message_node(&started.assistant_message_id)
            .expect("assistant node");
        assert!(asst.content.contains("\"role\": \"researcher\""));
        assert!(asst.content.contains("\"status\": \"completed\""));
        assert!(asst
            .content
            .contains("Final synthesis: Researcher verified notes.txt."));
    });
}
