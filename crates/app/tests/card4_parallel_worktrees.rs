//! Card 4.3 (M18 R2) end-to-end integration tests:
//! 1. Parallel `Builder` sub-runs on the SAME Git repo get isolated `<data_dir>/worktrees/<run_id>`
//!    worktrees (branch `noexp/<run_id>`), inherit dirty parent state via U16 `create_checkpoint`,
//!    never overwrite each other, merge cleanly on first completion and report verbatim conflicting
//!    files without auto-resolving on second completion, and leave zero worktrees/branches behind.
//! 2. Read-only `Verifier` sub-run does NOT create a worktree.
//! 3. Non-Git workspace falls back to serial writes with an explicit user-facing Phase notice.
//! 4. `AppContext` startup cleans orphaned `<data_dir>/worktrees/*` worktrees & branches (R5).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{AppContext, SecretBackendMode};
use core::run::sub_run::SubRunSpec;
use core::tools::delegate::BuiltInRole;
use drivers::LocalWorkspaceHost;
use kernel::{EventSink, GlobalConfig, PermissionMode, RunEvent, WorkspaceHost};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{watch, Barrier};

struct RecordingSink {
    events: Mutex<Vec<RunEvent>>,
}

impl RecordingSink {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }

    fn phase_notes(&self) -> Vec<String> {
        self.events
            .lock()
            .expect("lock events")
            .iter()
            .filter_map(|e| match e {
                RunEvent::Phase(p) => p.detail.clone(),
                _ => None,
            })
            .collect()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.events.lock().expect("lock events").push(event);
    }
}

fn run_git_sync(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@noexp.local")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@noexp.local")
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
    fs::write(dir.join("shared.txt"), "line1=baseline\n").expect("write shared.txt");
    run_git_sync(dir, &["add", "."]);
    run_git_sync(dir, &["commit", "-m", "initial"]);
}

fn build_sse_tool_call(call_id: &str, name: &str, args_json: &str) -> String {
    let delta_chunk = serde_json::json!({
        "id": "cmpl-wt",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {
                "role": "assistant",
                "tool_calls": [{
                    "index": 0,
                    "id": call_id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": args_json
                    }
                }]
            },
            "finish_reason": null
        }]
    });
    let stop_chunk = serde_json::json!({
        "id": "cmpl-wt",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "tool_calls"
        }]
    });
    format!("data: {delta_chunk}\n\ndata: {stop_chunk}\n\ndata: [DONE]\n\n")
}

fn build_sse_text(text: &str) -> String {
    let chunk = serde_json::json!({
        "id": "cmpl-wt-text",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": { "role": "assistant", "content": text },
            "finish_reason": "stop"
        }]
    });
    format!("data: {chunk}\n\ndata: [DONE]\n\n")
}

async fn read_http_body(socket: &mut tokio::net::TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_len: usize = 0;
    loop {
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&raw[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if raw.len() >= end + content_len {
                break;
            }
        }
    }
    match header_end {
        Some(end) => String::from_utf8_lossy(&raw[end..]).into_owned(),
        None => String::new(),
    }
}

/// Spawns a local SSE model server whose response depends on the task brief and turn count:
/// - Turn 1: `workspace_read_file` on `shared.txt` (plus `dirty.txt` when brief asks)
/// - Turn 2 (for edit briefs): `workspace_edit_file` replacing `line1=baseline` with a brief-specific value
/// - Turn 3 (or Turn 2 for read-only brief): final assistant text.
async fn spawn_worktree_model_server(
    edit_barrier: Option<Arc<Barrier>>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let call_counter = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let barrier_c = edit_barrier.clone();
            let counter_c = Arc::clone(&call_counter);
            tokio::spawn(async move {
                let body = read_http_body(&mut socket).await;
                let req_json: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                let messages = req_json
                    .get("messages")
                    .and_then(|m| m.as_array())
                    .cloned()
                    .unwrap_or_default();
                let tool_msgs = messages
                    .iter()
                    .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("tool"))
                    .count();
                let full_text = body.clone();
                let seq = counter_c.fetch_add(1, Ordering::SeqCst);

                let sse = if full_text.contains("TASK_READ_ONLY") {
                    if tool_msgs == 0 {
                        build_sse_tool_call(
                            &format!("call-ro-{seq}"),
                            "workspace_read_file",
                            r#"{"path":"shared.txt"}"#,
                        )
                    } else {
                        build_sse_text("Verified shared.txt read-only.")
                    }
                } else if full_text.contains("TASK_NON_GIT") {
                    if tool_msgs == 0 {
                        build_sse_tool_call(
                            &format!("call-ng-r-{seq}"),
                            "workspace_read_file",
                            r#"{"path":"notes.txt"}"#,
                        )
                    } else if tool_msgs == 1 {
                        build_sse_tool_call(
                            &format!("call-ng-e-{seq}"),
                            "workspace_edit_file",
                            r#"{"path":"notes.txt","old_string":"hello","new_string":"hello-edited"}"#,
                        )
                    } else {
                        build_sse_text("Edited notes.txt serially.")
                    }
                } else {
                    let replacement = if full_text.contains("TASK_EDIT_ALPHA") {
                        "line1=alpha-edit"
                    } else {
                        "line1=beta-edit"
                    };
                    if tool_msgs == 0 {
                        build_sse_tool_call(
                            &format!("call-r1-{seq}"),
                            "workspace_read_file",
                            r#"{"path":"dirty.txt"}"#,
                        )
                    } else if tool_msgs == 1 {
                        build_sse_tool_call(
                            &format!("call-r2-{seq}"),
                            "workspace_read_file",
                            r#"{"path":"shared.txt"}"#,
                        )
                    } else if tool_msgs == 2 {
                        // Synchronize both parallel builders right before editing so both edit concurrently!
                        if let Some(b) = barrier_c {
                            let _ = tokio::time::timeout(Duration::from_secs(10), b.wait()).await;
                        }
                        let args = serde_json::json!({
                            "path": "shared.txt",
                            "old_string": "line1=baseline",
                            "new_string": replacement
                        })
                        .to_string();
                        build_sse_tool_call(&format!("call-e-{seq}"), "workspace_edit_file", &args)
                    } else {
                        build_sse_text(&format!("Completed edit to {replacement}"))
                    }
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n{sse}"
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("http://{addr}/v1")
}

fn build_app_context(data_dir: &Path, base_url: &str) -> AppContext {
    let db_path = data_dir.join("app.sqlite");
    let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("open AppContext");
    let mut cfg = GlobalConfig::default();
    cfg.gateway_base_url = base_url.to_string();
    cfg.default_model = "gpt-test".to_string();
    ctx.store.save_config(&cfg).expect("save config");
    ctx
}

#[test]
fn card4_r2_parallel_builders_conflict_readonly_nongit_and_startup_orphan_cleanup() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");

    rt.block_on(async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("noexp-data");
        let repo_dir = tmp.path().join("repo");
        let nongit_dir = tmp.path().join("nongit");
        fs::create_dir_all(&data_dir).expect("mkdir data");
        fs::create_dir_all(&repo_dir).expect("mkdir repo");
        fs::create_dir_all(&nongit_dir).expect("mkdir nongit");
        init_git_repo(&repo_dir);
        fs::write(nongit_dir.join("notes.txt"), "hello\n").expect("write notes.txt");

        // Pre-create an orphaned sub-run worktree to verify R5 startup orphan cleanup inside AppContext::new!
        let pre_host = LocalWorkspaceHost::new();
        let wt_parent = data_dir.join("worktrees");
        let (orphan_wt, orphan_branch) = pre_host
            .create_worktree_in(
                &repo_dir.to_string_lossy(),
                "noexp/orphan-sub-999",
                Some(&wt_parent.to_string_lossy()),
                None,
            )
            .await
            .expect("create orphan worktree");
        assert!(Path::new(&orphan_wt).exists());
        assert_eq!(orphan_branch, "noexp/orphan-sub-999");

        // Add an uncommitted dirty file in parent repo to verify U16 checkpoint snapshot inheritance!
        fs::write(repo_dir.join("dirty.txt"), "parent-uncommitted-payload\n")
            .expect("write dirty.txt");

        let barrier = Arc::new(Barrier::new(2));
        let base_url = spawn_worktree_model_server(Some(barrier)).await;
        let ctx = build_app_context(&data_dir, &base_url);

        // Verify startup cleaned the orphaned worktree and branch!
        assert!(
            !Path::new(&orphan_wt).exists(),
            "AppContext startup must clean orphaned worktree dir"
        );
        let orphan_branches = run_git_sync(&repo_dir, &["branch", "--list", "noexp/orphan-sub-999"]);
        assert!(
            orphan_branches.trim().is_empty(),
            "AppContext startup must delete orphaned branch: {orphan_branches}"
        );

        // Bind Git workspace to a conversation with Auto mode so edits run without approval prompt.
        let conv = ctx
            .store
            .create_conversation(Some("R2 Parallel Worktree Test".to_string()), None, None)
            .expect("create conv");
        ctx.store
            .update_conversation_workspace(
                &conv.id,
                Some(&repo_dir.to_string_lossy()),
                None,
                None,
            )
            .expect("bind workspace");
        ctx.store
            .update_conversation_permission(&conv.id, PermissionMode::Yolo)
            .expect("set Auto");

        // 1. Launch two parallel Builder sub-runs editing `shared.txt` simultaneously.
        let sink = Arc::new(RecordingSink::new());
        let (_cancel_tx, cancel_rx_1) = watch::channel(false);
        let cancel_rx_2 = cancel_rx_1.clone();

        let spec1 = SubRunSpec {
            run_id: "sub-alpha".to_string(),
            parent_run_id: "root-r2".to_string(),
            conversation_id: conv.id.clone(),
            role: BuiltInRole::Builder,
            custom_role: None,
            task_brief: "TASK_EDIT_ALPHA: read dirty.txt and edit shared.txt".to_string(),
            model_id: "gpt-test".to_string(),
            enable_thinking: false,
            enable_browser: false,
            parent_tainted_by_untrusted: false,
            max_steps: 6,
            max_duration: Duration::from_secs(30),
            cancel_rx: cancel_rx_1,
        };
        let spec2 = SubRunSpec {
            run_id: "sub-beta".to_string(),
            parent_run_id: "root-r2".to_string(),
            conversation_id: conv.id.clone(),
            role: BuiltInRole::Builder,
            custom_role: None,
            task_brief: "TASK_EDIT_BETA: read dirty.txt and edit shared.txt".to_string(),
            model_id: "gpt-test".to_string(),
            enable_thinking: false,
            enable_browser: false,
            parent_tainted_by_untrusted: false,
            max_steps: 6,
            max_duration: Duration::from_secs(30),
            cancel_rx: cancel_rx_2,
        };

        let sink_dyn: Arc<dyn EventSink> = sink.clone();
        let (res1, res2) = tokio::join!(
            ctx.runner.execute_sub_run(spec1, Arc::clone(&sink_dyn)),
            ctx.runner.execute_sub_run(spec2, Arc::clone(&sink_dyn))
        );
        let out1 = res1.expect("sub-alpha succeeded");
        let out2 = res2.expect("sub-beta succeeded");

        // Exactly one merged cleanly and the other reported verbatim conflict on `shared.txt`!
        let conflicts: Vec<&Vec<String>> = [&out1.merge_conflict_files, &out2.merge_conflict_files]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect();
        assert_eq!(
            conflicts.len(),
            1,
            "Exactly one parallel builder must report merge conflict; out1={out1:?} out2={out2:?}"
        );
        assert!(
            conflicts[0].iter().any(|f| f == "shared.txt"),
            "Conflict file list must contain shared.txt verbatim: {:?}",
            conflicts[0]
        );
        let conflict_content = if !out1.merge_conflict_files.is_empty() {
            &out1.content
        } else {
            &out2.content
        };
        assert!(
            conflict_content.contains("[Worktree Merge Conflict]")
                && conflict_content.contains("shared.txt"),
            "Conflict content must surface conflict verbatim: {conflict_content}"
        );

        // Parent repo must have the winner's edit intact (zero corruption/conflict markers).
        let final_shared = fs::read_to_string(repo_dir.join("shared.txt")).expect("read shared");
        assert!(
            final_shared == "line1=alpha-edit\n" || final_shared == "line1=beta-edit\n",
            "Parent shared.txt must contain clean winner edit, got: {final_shared:?}"
        );
        assert!(!final_shared.contains("<<<<<<<"));

        // Zero leftover worktrees and zero leftover noexp/* branches.
        let leftover_wt: Vec<_> = if wt_parent.exists() {
            fs::read_dir(&wt_parent)
                .expect("read wt_parent")
                .filter_map(|e| e.ok())
                .collect()
        } else {
            Vec::new()
        };
        assert!(
            leftover_wt.is_empty(),
            "Expected zero leftover worktree dirs, found: {leftover_wt:?}"
        );
        let leftover_branches = run_git_sync(&repo_dir, &["branch", "--list", "noexp/*"]);
        assert!(
            leftover_branches.trim().is_empty(),
            "Expected zero leftover noexp/* branches, found: {leftover_branches:?}"
        );
        assert_eq!(ctx.runner.resources().owned_resources("sub-alpha"), 0);
        assert_eq!(ctx.runner.resources().owned_resources("sub-beta"), 0);

        // 2. Read-only Verifier sub-run MUST NOT create any worktree.
        let spec_ro = SubRunSpec {
            run_id: "sub-verifier-ro".to_string(),
            parent_run_id: "root-r2".to_string(),
            conversation_id: conv.id.clone(),
            role: BuiltInRole::Verifier,
            custom_role: None,
            task_brief: "TASK_READ_ONLY: inspect shared.txt".to_string(),
            model_id: "gpt-test".to_string(),
            enable_thinking: false,
            enable_browser: false,
            parent_tainted_by_untrusted: false,
            max_steps: 4,
            max_duration: Duration::from_secs(20),
            cancel_rx: _cancel_tx.subscribe(),
        };
        let out_ro = ctx
            .runner
            .execute_sub_run(spec_ro, Arc::clone(&sink_dyn))
            .await
            .expect("verifier sub-run succeeded");
        assert!(out_ro.merge_conflict_files.is_empty());
        assert_eq!(ctx.runner.resources().owned_resources("sub-verifier-ro"), 0);
        let ro_branches = run_git_sync(&repo_dir, &["branch", "--list", "noexp/*"]);
        assert!(ro_branches.trim().is_empty());

        // 3. Non-Git workspace falls back to serial writes with explicit user-facing Phase notice.
        let conv_ng = ctx
            .store
            .create_conversation(Some("Non-Git Fallback".to_string()), None, None)
            .expect("create nongit conv");
        ctx.store
            .update_conversation_workspace(
                &conv_ng.id,
                Some(&nongit_dir.to_string_lossy()),
                None,
                None,
            )
            .expect("bind nongit workspace");
        ctx.store
            .update_conversation_permission(&conv_ng.id, PermissionMode::Yolo)
            .expect("set Auto");
        let sink_ng = Arc::new(RecordingSink::new());
        let spec_ng = SubRunSpec {
            run_id: "sub-nongit".to_string(),
            parent_run_id: "root-r2".to_string(),
            conversation_id: conv_ng.id.clone(),
            role: BuiltInRole::Builder,
            custom_role: None,
            task_brief: "TASK_NON_GIT: edit notes.txt".to_string(),
            model_id: "gpt-test".to_string(),
            enable_thinking: false,
            enable_browser: false,
            parent_tainted_by_untrusted: false,
            max_steps: 5,
            max_duration: Duration::from_secs(20),
            cancel_rx: _cancel_tx.subscribe(),
        };
        let sink_ng_dyn: Arc<dyn EventSink> = sink_ng.clone();
        let _out_ng = ctx
            .runner
            .execute_sub_run(spec_ng, sink_ng_dyn)
            .await
            .expect("nongit sub-run succeeded");
        let notes_after = fs::read_to_string(nongit_dir.join("notes.txt")).expect("read notes");
        assert_eq!(notes_after.trim(), "hello-edited");
        let notes_phases = sink_ng.phase_notes();
        assert!(
            notes_phases
                .iter()
                .any(|n| n.contains("not a Git repository") && n.contains("serial writes")),
            "Expected explicit non-Git serial fallback Phase notice, got: {notes_phases:?}"
        );
    });
}

async fn spawn_verifier_gate_model_server(
    verifier_seen_contents: Arc<Mutex<Vec<String>>>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let call_counter = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let seen_c = Arc::clone(&verifier_seen_contents);
            let counter_c = Arc::clone(&call_counter);
            tokio::spawn(async move {
                let body = read_http_body(&mut socket).await;
                let req_json: serde_json::Value =
                    serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                let messages = req_json
                    .get("messages")
                    .and_then(|m| m.as_array())
                    .cloned()
                    .unwrap_or_default();
                let tool_msgs: Vec<String> = messages
                    .iter()
                    .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("tool"))
                    .filter_map(|m| m.get("content").and_then(|c| c.as_str()).map(ToString::to_string))
                    .collect();
                let seq = counter_c.fetch_add(1, Ordering::SeqCst);

                let sse = if body.contains("Evaluate whether the worker output satisfies the acceptance criteria") {
                    // Verifier sub-run: reads shared.txt from the worker's worktree first, then decides!
                    if tool_msgs.is_empty() {
                        build_sse_tool_call(
                            &format!("call-ver-read-{seq}"),
                            "workspace_read_file",
                            r#"{"path":"shared.txt"}"#,
                        )
                    } else {
                        seen_c.lock().expect("lock seen").push(tool_msgs[0].clone());
                        let should_pass = body.contains("ACCEPT_FLOW") && tool_msgs[0].contains("line1=verified-ok");
                        if should_pass {
                            build_sse_text(r#"{"passed": true, "criteria": [{"text": "shared.txt contains line1=verified-ok", "result": "met", "checked": "workspace_read_file shared.txt"}], "rework": ""}"#)
                        } else {
                            build_sse_text(r#"{"passed": false, "criteria": [{"text": "shared.txt contains line1=verified-ok", "result": "not_met", "checked": "workspace_read_file shared.txt"}], "rework": "Rejected by verifier; do not merge."}"#)
                        }
                    }
                } else if body.contains("REJECT_FLOW") || body.contains("ACCEPT_FLOW") {
                    // Worker sub-run (software_engineer): read shared.txt, edit it, conclude.
                    let replacement = if body.contains("ACCEPT_FLOW") {
                        "line1=verified-ok"
                    } else {
                        "line1=rejected-edit"
                    };
                    if tool_msgs.is_empty() {
                        build_sse_tool_call(
                            &format!("call-wk-read-{seq}"),
                            "workspace_read_file",
                            r#"{"path":"shared.txt"}"#,
                        )
                    } else if tool_msgs.len() == 1 {
                        let args = serde_json::json!({
                            "path": "shared.txt",
                            "old_string": "line1=baseline",
                            "new_string": replacement
                        })
                        .to_string();
                        build_sse_tool_call(&format!("call-wk-edit-{seq}"), "workspace_edit_file", &args)
                    } else {
                        build_sse_text(&format!("Edited shared.txt to {replacement}."))
                    }
                } else {
                    build_sse_text("Done.")
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n{sse}"
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("http://{addr}/v1")
}

#[test]
fn r2_verifier_rejection_discards_worktree_without_touching_parent_head_and_verifier_accept_merges()
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");

    rt.block_on(async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("noexp-data");
        let repo_dir = tmp.path().join("repo");
        fs::create_dir_all(&data_dir).expect("mkdir data");
        fs::create_dir_all(&repo_dir).expect("mkdir repo");
        init_git_repo(&repo_dir);

        let initial_head = run_git_sync(&repo_dir, &["rev-parse", "HEAD"]).trim().to_string();
        let verifier_seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let base_url = spawn_verifier_gate_model_server(Arc::clone(&verifier_seen)).await;
        let ctx = build_app_context(&data_dir, &base_url);

        let conv = ctx
            .store
            .create_conversation(Some("R2 Verifier Gate Test".to_string()), None, None)
            .expect("create conv");
        ctx.store
            .update_conversation_workspace(
                &conv.id,
                Some(&repo_dir.to_string_lossy()),
                None,
                None,
            )
            .expect("bind workspace");
        ctx.store
            .update_conversation_permission(&conv.id, PermissionMode::Yolo)
            .expect("set Auto");

        let delegate_exec = core::orchestrate::DefaultDelegateExecutor::new(ctx.runner.clone());
        let sink: Arc<dyn EventSink> = Arc::new(RecordingSink::new());
        let (_cancel_tx, cancel_rx) = watch::channel(false);

        // Case A: Verifier rejects initial attempt AND rework attempt -> parent HEAD & shared.txt
        // MUST remain 100% unchanged, with 0 leftover worktrees and 0 leftover branches!
        let reject_args = serde_json::json!({
            "role": "software_engineer",
            "task": "REJECT_FLOW: edit shared.txt",
            "acceptance_criteria": "Must pass independent verification before merging."
        })
        .to_string();
        let reject_raw = core::run::delegate_port::DelegateExecutor::execute_delegate(
            &delegate_exec,
            core::run::delegate_port::DelegateExecutionRequest {
                parent_run_id: "root-reject".to_string(),
                conversation_id: conv.id.clone(),
                message_id: "msg-reject".to_string(),
                model_id: "gpt-test".to_string(),
                enable_thinking: false,
                enable_browser: false,
                parent_tainted_by_untrusted: false,
                parent_remaining_steps: 20,
                parent_remaining_duration: Duration::from_secs(60),
                raw_arguments: reject_args,
                cancel_rx: cancel_rx.clone(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("delegate reject call returned payload");
        assert!(
            reject_raw.contains("\"incomplete\"") && reject_raw.contains("\"verified\":false"),
            "Rejected delegation must report incomplete & verified=false: {reject_raw}"
        );

        // Verifier must have inspected the worker's worktree edit (`line1=rejected-edit`) while parent stayed untouched!
        {
            let seen = verifier_seen.lock().expect("lock seen");
            assert!(
                seen.len() >= 2 && seen.iter().all(|s| s.contains("line1=rejected-edit")),
                "Verifier must inspect worker's isolated worktree on initial + rework, saw: {seen:?}"
            );
        }
        assert_eq!(
            run_git_sync(&repo_dir, &["rev-parse", "HEAD"]).trim(),
            initial_head,
            "Parent HEAD MUST remain 100% unchanged after Verifier rejection"
        );
        assert_eq!(
            fs::read_to_string(repo_dir.join("shared.txt")).expect("read shared"),
            "line1=baseline\n",
            "Parent shared.txt MUST remain 100% unchanged after Verifier rejection"
        );
        let wt_parent = data_dir.join("worktrees");
        let leftover_wt: Vec<_> = if wt_parent.exists() {
            fs::read_dir(&wt_parent)
                .expect("read wt_parent")
                .filter_map(|e| e.ok())
                .collect()
        } else {
            Vec::new()
        };
        assert!(leftover_wt.is_empty(), "Expected 0 leftover worktrees, got: {leftover_wt:?}");
        assert!(
            run_git_sync(&repo_dir, &["branch", "--list", "noexp/*"]).trim().is_empty(),
            "Expected 0 leftover noexp/* branches after rejection"
        );

        // Case B: Verifier approves after inspecting the worker's worktree -> NOW edits merge into parent!
        let accept_args = serde_json::json!({
            "role": "software_engineer",
            "task": "ACCEPT_FLOW: edit shared.txt",
            "acceptance_criteria": "Must contain line1=verified-ok."
        })
        .to_string();
        let accept_raw = core::run::delegate_port::DelegateExecutor::execute_delegate(
            &delegate_exec,
            core::run::delegate_port::DelegateExecutionRequest {
                parent_run_id: "root-accept".to_string(),
                conversation_id: conv.id.clone(),
                message_id: "msg-accept".to_string(),
                model_id: "gpt-test".to_string(),
                enable_thinking: false,
                enable_browser: false,
                parent_tainted_by_untrusted: false,
                parent_remaining_steps: 20,
                parent_remaining_duration: Duration::from_secs(60),
                raw_arguments: accept_args,
                cancel_rx,
            },
            sink,
        )
        .await
        .expect("delegate accept call returned payload");
        assert!(
            accept_raw.contains("\"completed\"") && accept_raw.contains("\"verified\":true"),
            "Accepted delegation must report completed & verified=true: {accept_raw}"
        );
        assert_eq!(
            fs::read_to_string(repo_dir.join("shared.txt")).expect("read shared after accept"),
            "line1=verified-ok\n",
            "Parent shared.txt MUST receive merged edits ONLY after Verifier approves"
        );
        assert!(
            run_git_sync(&repo_dir, &["branch", "--list", "noexp/*"]).trim().is_empty(),
            "Expected 0 leftover noexp/* branches after accepted merge"
        );
    });
}
