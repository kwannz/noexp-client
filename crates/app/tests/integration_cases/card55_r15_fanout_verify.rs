//! 职责：`crates/app` 集成测试用例模块 `card55_r15_fanout_verify`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Card 5.5 Item 4 (R15) verification-status truthfulness & M8 v2 Builder JSON parsing E2E tests:
//! - Branch with terminal command exiting 0 -> `verification_status == "passed"`
//! - Branch with terminal command exiting non-zero -> `verification_status == "failed"`
//! - Branch with zero terminal commands -> `verification_status == "unverified"`
//! - Branch returning M8 v2 JSON (`completed` / `incomplete` / `failed`) extracts conclusion & honors status.
//! All four branches run `kernel::DEFAULT_MODEL_ID` against a loopback Responses gateway; the
//! gateway tells them apart by first-turn order and by the call ids it hands out.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::responses;
use crate::support;
use kernel::PermissionMode;
use tokio::net::TcpListener;

fn run_git_sync(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "fanout-verify")
        .env("GIT_AUTHOR_EMAIL", "verify@noexp.local")
        .env("GIT_COMMITTER_NAME", "fanout-verify")
        .env("GIT_COMMITTER_EMAIL", "verify@noexp.local")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_git_repo(dir: &Path) {
    run_git_sync(dir, &["init", "-b", "main"]);
    fs::write(dir.join("app.txt"), "baseline\n").expect("write app.txt");
    run_git_sync(dir, &["add", "."]);
    run_git_sync(dir, &["commit", "-m", "initial"]);
}

#[test]
fn r15_real_verification_status_from_grounding_ledger_and_m8_v2_json_parsing() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let data_dir = tempfile::tempdir().expect("data dir");
            let repo_dir = tempfile::tempdir().expect("repo dir");
            init_git_repo(repo_dir.path());

            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
            let ctx = support::context(data_dir.path(), listener.local_addr().expect("address"), "temporary-test-value");
            let workers = AtomicUsize::new(0);
            let gateway = responses::routed(listener, 6, move |req, index| {
                assert_eq!(req["model"], kernel::DEFAULT_MODEL_ID);
                let input = req["input"].as_array().expect("worker input");
                let result = input.iter().find(|item| item["type"] == "function_call_output");
                let response = if let Some(result) = result {
                    let output = result["output"].as_str().expect("tool output");
                    let text = match result["call_id"].as_str().expect("call id") {
                        "c_pass" => {
                            assert!(output.contains("observed-exit-0"));
                            r#"{"status":"completed","summary":"Verified clean build","evidence":[],"unverified":[],"blockers":[]}"#
                        }
                        "c_fail" => {
                            assert!(output.contains("observed-exit-1"));
                            "Tried running check."
                        }
                        id => panic!("unrecognized worker tool call {id}"),
                    };
                    responses::completed(&format!("resp_{index}"), responses::message(text))
                } else {
                    match workers.fetch_add(1, Ordering::SeqCst) {
                        0 => responses::tool_call("c_pass", "bash", r#"{"command":"echo observed-exit-0; exit 0"}"#),
                        1 => responses::tool_call("c_fail", "bash", r#"{"command":"echo observed-exit-1; exit 1"}"#),
                        2 => responses::streamed("resp_incomplete", "", &[r#"{"status":"incomplete","summary":"Partial patch","evidence":[],"unverified":["unit tests"],"blockers":[]}"#], Some(serde_json::json!({"input_tokens":0,"output_tokens":0,"total_tokens":0}))),
                        3 => responses::streamed("resp_failed", "", &[r#"{"status":"failed","summary":"Cannot compile","evidence":[],"unverified":[],"blockers":["missing dep"]}"#], Some(serde_json::json!({"output_tokens":3}))),
                        idx => panic!("unexpected fifth worker {idx}"),
                    }
                };
                std::future::ready(response)
            });

            let conv = ctx
                .create_conversation(Some("Verify Truth".to_string()), Some(kernel::DEFAULT_MODEL_ID.into()), None)
                .expect("conv");
            let repo_str = repo_dir.path().to_string_lossy().into_owned();
            ctx.bind_workspace(&conv.id, Some(&repo_str)).expect("bind");
            ctx.create_git_worktree(&conv.id, "yolo-verify-wt")
                .await
                .expect("create yolo worktree");
            ctx.set_conversation_permission(&conv.id, PermissionMode::Yolo)
                .await
                .expect("yolo mode");

            let sink = ctx.broadcast_sink();
            let session = ctx
                .start_prompt_fanout(
                    &conv.id,
                    "Verify truthfulness",
                    &vec![kernel::DEFAULT_MODEL_ID.into(); 4],
                    sink.clone(),
                )
                .await
                .expect("start fanout");

            assert_eq!(session.branches.len(), 4);
            assert!(session.branches.iter().all(|branch| branch.model_id == kernel::DEFAULT_MODEL_ID));
            assert_eq!(session.branches.iter().map(|branch| &branch.worktree_path)
                .collect::<std::collections::HashSet<_>>().len(), 4);

            let b_pass = session.branches.iter().find(|b| b.reply.contains("Verified clean build")).expect("pass");
            assert_eq!(b_pass.status, "completed");
            assert_eq!(b_pass.verification_status, "passed");
            assert_eq!(b_pass.reply, "Verified clean build");

            let b_cmd_fail = session.branches.iter().find(|b| b.reply.contains("Tried running check.")).expect("cmd fail");
            assert_eq!(b_cmd_fail.status, "completed");
            assert_eq!(b_cmd_fail.verification_status, "failed");
            assert_eq!(b_cmd_fail.reply, "Tried running check.");

            let b_inc = session.branches.iter().find(|b| b.reply.contains("Partial patch")).expect("inc");
            assert_eq!(b_inc.status, "incomplete");
            assert_eq!(b_inc.verification_status, "unverified");
            assert!(b_inc.reply.contains("Partial patch"));
            assert!(b_inc.reply.contains("Unverified: unit tests"));

            let b_jfail = session.branches.iter().find(|b| b.reply.contains("Cannot compile")).expect("jfail");
            assert_eq!(b_jfail.status, "failed");
            assert_eq!(b_jfail.verification_status, "failed");
            assert!(b_jfail.reply.contains("Cannot compile"));
            assert!(b_jfail.reply.contains("Blockers: missing dep"));
            assert!(b_jfail.error.is_some());

            let persisted = ctx.get_fanout_session(Some(&session.session_id), None)
                .expect("load SQLite fanout session").expect("saved session");
            for branch in [b_pass, b_cmd_fail, b_inc, b_jfail] {
                let saved = persisted.branches.iter().find(|saved| saved.branch_id == branch.branch_id)
                    .expect("saved branch");
                assert_eq!((&saved.status, &saved.verification_status), (&branch.status, &branch.verification_status),
                    "SQLite keeps the verification outcome the fanout API returned");
            }

            ctx.discard_fanout(&session.session_id, sink)
                .await
                .expect("discard cleanup");
            tokio::time::timeout(std::time::Duration::from_secs(5), gateway).await
                .expect("all four branches completed").expect("Responses peer");
        });
}
