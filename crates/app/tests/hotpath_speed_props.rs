//! 职责：Phase 6 热路径提速与 `#132` 修复项（`#6` 委托工作树合并/回滚守卫）的属性测试与端到端契约验证。
//! 边界与依赖：归属 `crates/app/tests/` 独立集成测试目标，仅使用独立临时目录、真实 `git` 仓库与本地环回测试网关。
//! 核心不变量/约束：纯问答 `0` 检查点、变更前至多 `1` 次惰性检查点、SWR 目录 `<1 ms` 非阻塞刷新、零拷贝预序列化 SSE 与终态前刷盘栅栏、`WsPoolKey` 单射隔离且零密钥泄漏。

#[allow(dead_code)]
#[path = "../../../tests/support/responses.rs"]
mod responses;
#[allow(dead_code)]
mod support;

use std::fs;
use std::path::Path;
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::pi::{should_materialize_turn_checkpoint, LazyTurnCheckpoint};
use app::{AppContext, EventReplayLog, SequencedStreamEvent};
use drivers::workspace_git::{create_turn_checkpoint, rollback_checkpoint};
use kernel::pi::{BeforeToolCallRequest, PiBridgeOp};
use kernel::{
    EventSink, GlobalConfig, ModelClient, ModelSpec, PermissionMode, RunDeltaPayload, RunEvent,
    RunPhase, SendMessageRequest, DEFAULT_MODEL_ID,
};
use net::pi_gateway_proxy::{WsLaneKind, WsPoolKey};
use net::sse::CatalogPersistence;
use net::HttpModelClient;
use proptest::prelude::*;
use proptest::test_runner::{Config as PropConfig, TestRunner};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::Notify;

fn git(root: &Path, args: &[&str]) -> String {
    let out = ProcessCommand::new("git")
        .current_dir(root)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn send_req(conv_id: &str, text: &str) -> SendMessageRequest {
    SendMessageRequest {
        conversation_id: conv_id.to_owned(),
        parent_id: None,
        content: text.to_owned(),
        model: Some(DEFAULT_MODEL_ID.to_owned()),
        skill_id: None,
        attachments: Vec::new(),
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    }
}

async fn run_turn_to_completion(ctx: &AppContext, conv_id: &str, prompt: &str) {
    let done = Arc::new(Notify::new());
    let done_sink = Arc::clone(&done);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| match ev {
        RunEvent::Done(_) => done_sink.notify_one(),
        RunEvent::Phase(p) if p.phase == RunPhase::Cancelled => done_sink.notify_one(),
        RunEvent::Error(e) if e.terminal => done_sink.notify_one(),
        _ => {}
    });
    ctx.send_message(send_req(conv_id, prompt), sink)
        .expect("send_message");
    tokio::time::timeout(Duration::from_secs(20), done.notified())
        .await
        .expect("turn finished");
}

#[test]
fn proptest_lazy_checkpoint_materializes_at_most_once_strictly_before_first_mutating_tool() {
    let tool_strat = prop_oneof![
        Just("read".to_owned()),
        Just("grep".to_owned()),
        Just("find".to_owned()),
        Just("ls".to_owned()),
        Just("remember".to_owned()),
        Just("delegate".to_owned()),
        Just("ego_browser_run".to_owned()),
        Just("edit".to_owned()),
        Just("write".to_owned()),
        Just("bash".to_owned()),
        Just("UserBash".to_owned()),
        "[a-z]{3,8}".prop_map(|s| format!("mcp__srv__{s}")),
    ];
    let mut runner = TestRunner::new(PropConfig::with_cases(128));
    runner
        .run(&prop::collection::vec(tool_strat, 0..24), |seq| {
            let is_mut = |t: &str| {
                matches!(t, "edit" | "write" | "bash" | "UserBash") || t.starts_with("mcp__")
            };
            let first_mut_idx = seq.iter().position(|t| is_mut(t));
            let mut state = LazyTurnCheckpoint::Unneeded;
            let mut materialized_at = Vec::new();
            for (idx, tool) in seq.iter().enumerate() {
                let (op, req): (PiBridgeOp, BeforeToolCallRequest) = if tool == "UserBash" {
                    (
                        PiBridgeOp::UserBash,
                        serde_json::from_value(
                            json!({"toolName": "bash", "kind": "user_bash", "input": {}}),
                        )
                        .expect("req"),
                    )
                } else {
                    (
                        PiBridgeOp::BeforeToolCall,
                        serde_json::from_value(json!({"toolName": tool, "input": {}}))
                            .expect("req"),
                    )
                };
                if matches!(state, LazyTurnCheckpoint::Unneeded)
                    && should_materialize_turn_checkpoint(op, &req)
                {
                    materialized_at.push(idx);
                    state = LazyTurnCheckpoint::Created(format!("cp-{idx}"));
                }
            }
            match first_mut_idx {
                None => {
                    assert!(materialized_at.is_empty());
                    assert_eq!(state, LazyTurnCheckpoint::Unneeded);
                }
                Some(expected_idx) => {
                    assert_eq!(materialized_at, vec![expected_idx]);
                    assert_eq!(
                        state,
                        LazyTurnCheckpoint::Created(format!("cp-{expected_idx}"))
                    );
                }
            }
            Ok(())
        })
        .expect("lazy checkpoint proptest");
}

#[test]
fn proptest_optimized_git_checkpoint_preserves_head_index_and_exact_rollback_fidelity() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("repo");
    fs::create_dir(&root).expect("repo");
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("a.txt"), "committed-a\n").expect("a.txt");
    fs::write(root.join("b.txt"), "committed-b\n").expect("b.txt");
    git(&root, &["add", "a.txt", "b.txt"]);
    git(&root, &["commit", "-m", "seed"]);

    let mut runner = TestRunner::new(PropConfig::with_cases(16));
    let strat = (
        "[a-zA-Z0-9 _-]{1,40}",
        "[a-zA-Z0-9 _-]{1,40}",
        "[a-zA-Z0-9 _-]{1,40}",
        "[a-zA-Z0-9 _-]{1,40}",
    );
    let step = AtomicUsize::new(0);
    runner
        .run(&strat, |(staged_a, dirty_a, untracked_u, post_mut)| {
            let n = step.fetch_add(1, Ordering::Relaxed);
            fs::write(root.join("a.txt"), &staged_a).expect("write staged a");
            git(&root, &["add", "a.txt"]);
            fs::write(root.join("a.txt"), &dirty_a).expect("write dirty a");
            fs::write(root.join("untracked.txt"), &untracked_u).expect("write untracked");

            let head_before = git(&root, &["rev-parse", "HEAD"]);
            let index_before = fs::read(root.join(".git/index")).expect("read index");
            let root_str = root.to_str().expect("utf8");
            let conv = format!("conv-prop-{n}");
            let label = format!("turn-{n}");

            let cp = rt
                .block_on(create_turn_checkpoint(&conv, root_str, n as u32, &label))
                .expect("create checkpoint");
            assert_eq!(git(&root, &["rev-parse", "HEAD"]), head_before);
            assert_eq!(
                fs::read(root.join(".git/index")).expect("index after cp"),
                index_before
            );

            fs::write(root.join("a.txt"), &post_mut).expect("mutate a");
            fs::remove_file(root.join("untracked.txt")).expect("remove untracked");
            fs::write(root.join("extra_mut.txt"), "noise").expect("extra");

            rt.block_on(rollback_checkpoint(root_str, &cp.snapshot_ref))
                .expect("rollback");

            assert_eq!(
                fs::read_to_string(root.join("a.txt")).expect("restored a"),
                dirty_a
            );
            assert_eq!(
                fs::read_to_string(root.join("untracked.txt")).expect("restored untracked"),
                untracked_u
            );
            assert!(!root.join("extra_mut.txt").exists());
            assert_eq!(git(&root, &["rev-parse", "HEAD"]), head_before);
            assert_eq!(
                fs::read(root.join(".git/index")).expect("index after rollback"),
                index_before
            );
            Ok(())
        })
        .expect("checkpoint rollback proptest");
}

#[test]
fn proptest_ws_pool_key_enforces_injective_isolation_and_zero_secret_leakage() {
    let lane_strat = prop_oneof![
        Just(WsLaneKind::Main),
        Just(WsLaneKind::Auxiliary),
        Just(WsLaneKind::Compaction),
        "[a-z0-9_-]{3,12}".prop_map(WsLaneKind::Side),
    ];
    let strat = (
        prop_oneof![
            Just("https://api.noexp.ai/v1"),
            Just("https://zeus.noexp.ai/v1"),
        ],
        "sk-[a-zA-Z0-9]{12,24}",
        "sk-[a-zA-Z0-9]{12,24}",
        "hdr-sec-[a-zA-Z0-9]{10,16}",
        "[a-z0-9-]{4,16}",
        "[a-z0-9-]{4,16}",
        lane_strat.clone(),
        lane_strat,
    );
    let mut runner = TestRunner::new(PropConfig::with_cases(128));
    runner
        .run(
            &strat,
            |(origin, key_a, key_b, hdr_secret, conv_a, conv_b, lane_a, lane_b)| {
                let headers = vec![("X-Tenant-Token".to_owned(), hdr_secret.clone())];
                let k1 = WsPoolKey::new(origin, &key_a, &headers, &conv_a, lane_a.clone());
                let k1_slash = WsPoolKey::new(
                    &format!("{}/", origin.to_ascii_uppercase()),
                    &format!("  {key_a}  "),
                    &headers,
                    &conv_a,
                    lane_a.clone(),
                );
                assert_eq!(
                    k1, k1_slash,
                    "origin case/slash and key trim must normalize"
                );

                let dbg = format!("{k1:?}");
                assert!(!dbg.contains(&key_a), "raw api_key leaked in Debug: {dbg}");
                assert!(
                    !dbg.contains(&hdr_secret),
                    "raw extra header secret leaked in Debug: {dbg}"
                );

                if key_a != key_b {
                    let k_diff_key =
                        WsPoolKey::new(origin, &key_b, &headers, &conv_a, lane_a.clone());
                    assert_ne!(k1, k_diff_key);
                }
                if conv_a != conv_b {
                    let k_diff_conv =
                        WsPoolKey::new(origin, &key_a, &headers, &conv_b, lane_a.clone());
                    assert_ne!(k1, k_diff_conv);
                }
                if lane_a != lane_b {
                    let k_diff_lane = WsPoolKey::new(origin, &key_a, &headers, &conv_a, lane_b);
                    assert_ne!(k1, k_diff_lane);
                }
                let k_diff_hdr = WsPoolKey::new(origin, &key_a, &[], &conv_a, lane_a);
                assert_ne!(k1, k_diff_hdr);
                Ok(())
            },
        )
        .expect("WsPoolKey isolation proptest");
}

struct MemoryCatalogHook {
    stored: Mutex<Option<Vec<ModelSpec>>>,
    saves: AtomicUsize,
}

impl CatalogPersistence for MemoryCatalogHook {
    fn load(&self, _origin: &str, _api_key_hash: &str) -> Option<Vec<ModelSpec>> {
        self.stored.lock().expect("lock").clone()
    }

    fn save(&self, _origin: &str, _api_key_hash: &str, models: &[ModelSpec]) {
        *self.stored.lock().expect("lock") = Some(models.to_vec());
        self.saves.fetch_add(1, Ordering::SeqCst);
    }

    fn clear(&self, _origin: &str, _api_key_hash: &str) {
        *self.stored.lock().expect("lock") = None;
    }
}

#[test]
fn swr_model_catalog_serves_sub_millisecond_warm_lookups_and_revalidates_without_blocking() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let dir = tempfile::tempdir().expect("dir");
            let ctx = support::context(&dir.path().join("data"), addr, "sk-swr-test");

            let seeded = vec![ModelSpec {
                id: DEFAULT_MODEL_ID.to_owned(),
                name: "Persisted Seed".to_owned(),
                provider: "noexp".to_owned(),
                provider_id: kernel::default_provider_id(),
                context_window: Some(272_000),
                kind: kernel::ModelKind::Chat,
                is_estimated: false,
                supported_efforts: Vec::new(),
                default_effort: None,
                unsupported_efforts: Vec::new(),
            }];
            let hook = Arc::new(MemoryCatalogHook {
                stored: Mutex::new(Some(seeded)),
                saves: AtomicUsize::new(0),
            });
            ctx.bind_catalog_persistence(Arc::clone(&hook) as Arc<dyn CatalogPersistence>);

            let mut cfg = ctx.get_config().expect("cfg");
            cfg.api_key = "sk-swr-test".into();
            let t0 = Instant::now();
            for _ in 0..1_000 {
                let spec = ctx
                    .model_client
                    .model_spec(&cfg, DEFAULT_MODEL_ID, false)
                    .await
                    .expect("warm spec");
                assert_eq!(spec.id, DEFAULT_MODEL_ID);
            }
            let avg_us = t0.elapsed().as_secs_f64() * 1_000_000.0 / 1_000.0;
            assert!(
                avg_us < 200.0,
                "warm model_spec must be well under 1 ms (got {avg_us:.2} us/call)"
            );

            let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind2");
            let addr2 = listener2.local_addr().expect("addr2");
            let upstream_hits = Arc::new(AtomicUsize::new(0));
            let hits_gw = Arc::clone(&upstream_hits);
            let gw = tokio::spawn(async move {
                // Request 1: cold-hydration background revalidation (120 ms slow upstream)
                let (sock1, req1) = responses::read(&listener2).await;
                assert!(req1.line.starts_with("GET /v1/models "));
                hits_gw.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(120)).await;
                let v1 = json!({
                    "object": "list",
                    "data": [{"id": DEFAULT_MODEL_ID, "object": "model", "owned_by": "noexp", "display_name": "Hydrated V1"}]
                })
                .to_string();
                responses::reply(sock1, "200 OK", "application/json", &v1).await;

                // Request 2: TTL-expired SWR background revalidation (120 ms slow upstream)
                let (sock2, req2) = responses::read(&listener2).await;
                assert!(req2.line.starts_with("GET /v1/models "));
                hits_gw.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(120)).await;
                let v2 = json!({
                    "object": "list",
                    "data": [
                        {"id": DEFAULT_MODEL_ID, "object": "model", "owned_by": "noexp", "display_name": "Fresh From SWR"},
                        {"id": "claude-opus-4-6", "object": "model", "owned_by": "anthropic", "display_name": "Claude Opus 4.6"}
                    ]
                })
                .to_string();
                responses::reply(sock2, "200 OK", "application/json", &v2).await;
            });

            let client = HttpModelClient::for_loopback(addr2).expect("loopback");
            client.set_catalog_persistence(Arc::clone(&hook) as Arc<dyn CatalogPersistence>);
            client.set_catalog_swr_ttl(Duration::from_millis(25));
            let local_cfg = GlobalConfig {
                api_key: "sk-swr-test".into(),
                ..GlobalConfig::default()
            };
            let initial = client
                .model_spec(&local_cfg, DEFAULT_MODEL_ID, false)
                .await
                .expect("hydrated");
            assert_eq!(initial.name, "Persisted Seed");

            // Wait for V1 background refresh to settle, then let the 25 ms SWR TTL expire!
            for _ in 0..30 {
                if hook.saves.load(Ordering::SeqCst) >= 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(hook.saves.load(Ordering::SeqCst), 1);
            tokio::time::sleep(Duration::from_millis(35)).await;

            let swr_start = Instant::now();
            let stale_fast = client
                .model_spec(&local_cfg, DEFAULT_MODEL_ID, false)
                .await
                .expect("stale fast return");
            let swr_fg_ms = swr_start.elapsed().as_secs_f64() * 1000.0;
            assert!(
                swr_fg_ms < 30.0,
                "SWR foreground call must not block on 120ms /v1/models (took {swr_fg_ms:.2} ms)"
            );
            assert_eq!(stale_fast.name, "Hydrated V1");

            gw.await.expect("background SWR request served");
            for _ in 0..30 {
                if hook.saves.load(Ordering::SeqCst) >= 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(upstream_hits.load(Ordering::SeqCst), 2);
            assert_eq!(hook.saves.load(Ordering::SeqCst), 2);
            let refreshed = client
                .model_spec(&local_cfg, "claude-opus-4-6", false)
                .await
                .expect("newly discovered model");
            assert_eq!(refreshed.name, "Claude Opus 4.6");
        });
}

#[test]
fn zero_copy_sse_fanout_and_flush_before_terminal_barrier_hold_under_immediate_reload() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(async {
            let log = EventReplayLog::new();
            let mut subs: Vec<_> = (0..8)
                .map(|_| {
                    let s = log.subscribe_from(None);
                    drop(s.rx);
                    s.shared_rx
                })
                .collect();
            for idx in 0..64 {
                log.publish(RunEvent::Delta(RunDeltaPayload {
                    run_id: "run-zc".into(),
                    conversation_id: "conv-zc".into(),
                    message_id: "msg-zc".into(),
                    delta: format!("chunk-{idx} "),
                    seq: Some(idx + 1),
                }));
            }
            let first_events: Vec<Arc<SequencedStreamEvent>> = subs
                .iter_mut()
                .map(|rx| rx.try_recv().expect("fanout event"))
                .collect();
            let base_arc_ptr = Arc::as_ptr(&first_events[0]);
            let base_bytes_ptr = first_events[0].sse_frame().as_ptr();
            for ev in &first_events[1..] {
                assert_eq!(Arc::as_ptr(ev), base_arc_ptr);
                assert_eq!(ev.sse_frame().as_ptr(), base_bytes_ptr);
            }

            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let dir = tempfile::tempdir().expect("dir");
            let ctx = support::context(
                &dir.path().join("data"),
                listener.local_addr().expect("addr"),
                "sk-flush",
            );
            let conv = ctx
                .create_conversation(
                    Some("Flush Barrier".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conv");

            let chunks: Vec<String> = (0..120).map(|i| format!("seg-{i:03};")).collect();
            let expected_full: String = chunks.concat();
            let chunks_gw = chunks.clone();
            let gw = tokio::spawn(async move {
                let (sock, _) =
                    responses::accept_with(&listener, &responses::directory(&[DEFAULT_MODEL_ID]))
                        .await;
                let chunk_refs: Vec<&str> = chunks_gw.iter().map(String::as_str).collect();
                let sse = responses::streamed("resp_flush", "think-step", &chunk_refs, None);
                responses::reply(sock, "200 OK", "text/event-stream", &sse).await;
            });

            let ctx_observer = ctx.clone();
            let conv_id = conv.id.clone();
            let done_snap = Arc::new(Mutex::new(None));
            let done_snap_sink = Arc::clone(&done_snap);
            let done_notify = Arc::new(Notify::new());
            let done_notify_sink = Arc::clone(&done_notify);
            let mid_overlay_seen = Arc::new(AtomicUsize::new(0));
            let mid_seen_sink = Arc::clone(&mid_overlay_seen);
            let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| match &ev {
                RunEvent::Delta(_) => {
                    if mid_seen_sink.fetch_add(1, Ordering::Relaxed) == 20 {
                        let live_tree = ctx_observer
                            .get_conversation_tree(&conv_id)
                            .expect("live tree");
                        let last = live_tree.active_path.last().expect("active assistant");
                        assert!(
                            !last.content.is_empty(),
                            "live snapshot must overlay in-flight content"
                        );
                    }
                }
                RunEvent::Done(done) => {
                    let raw_db_tree = ctx_observer
                        .store
                        .get_tree_view(&conv_id)
                        .expect("raw db tree");
                    let db_msg = raw_db_tree
                        .nodes
                        .get(&done.message_id)
                        .expect("flushed assistant node")
                        .clone();
                    let link = ctx_observer
                        .store
                        .pi_session(&conv_id)
                        .expect("load pi_session");
                    let cursor_committed = link.is_some_and(|l| {
                        ctx_observer
                            .store
                            .get_projection_cursor(&l.session_id)
                            .ok()
                            .flatten()
                            .is_some_and(|c| c.indexed_byte_offset > 0)
                    });
                    *done_snap_sink.lock().expect("lock") =
                        Some((db_msg.content, cursor_committed));
                    done_notify_sink.notify_one();
                }
                _ => {}
            });

            ctx.send_message(send_req(&conv.id, "stream 120 segments"), sink)
                .expect("send_message");
            tokio::time::timeout(Duration::from_secs(15), done_notify.notified())
                .await
                .expect("done notified");
            gw.await.expect("gw");

            let (flushed_at_done, has_committed_offset) = done_snap
                .lock()
                .expect("lock")
                .clone()
                .expect("Done event must have fired");
            assert_eq!(
                flushed_at_done, expected_full,
                "SQLite assistant content must be 100% flushed BEFORE RunEvent::Done is emitted"
            );
            assert!(
                has_committed_offset,
                "pi JSONL projection offset must be committed BEFORE RunEvent::Done is emitted"
            );
        });
}

#[test]
fn delegate_worktree_skips_unverified_merge_preserves_failed_merge_and_cleans_up_on_cancel() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(async {
            let dir = tempfile::tempdir().expect("dir");
            let root = dir.path().join("ws");
            fs::create_dir(&root).expect("ws");
            git(&root, &["init", "-b", "main"]);
            fs::write(root.join("base.txt"), "clean\n").expect("seed");
            git(&root, &["add", "base.txt"]);
            git(&root, &["commit", "-m", "init"]);

            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let data_dir = dir.path().join("data");
            let ctx = support::context(&data_dir, listener.local_addr().expect("addr"), "sk-del");
            let conv = ctx
                .create_conversation(
                    Some("Delegate Safety".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conv");
            ctx.bind_workspace(&conv.id, Some(root.to_str().expect("utf8")))
                .expect("bind");
            ctx.store
                .update_conversation_permission(&conv.id, PermissionMode::Yolo)
                .expect("yolo");

            // Case A: Sub-run writes `unverified.txt`, verifier rejects both attempts -> NOT merged!
            let gw_unverified = tokio::spawn(async move {
                let dir_json = responses::directory(&[DEFAULT_MODEL_ID]);
                let scripted_bodies = [
                    responses::tool_call(
                        "c_del_1",
                        "delegate",
                        r#"{"role":"software_engineer","task":"draft unverified","acceptance_criteria":"must pass"}"#,
                    ),
                    responses::tool_call(
                        "c_w_0",
                        "write",
                        r#"{"path":"unverified.txt","content":"broken draft\n"}"#,
                    ),
                    responses::completed("r_w0", responses::message("Drafted.")),
                    responses::completed(
                        "r_v0",
                        responses::message(r#"{"passed":false,"summary":"missing requirement"}"#),
                    ),
                    responses::completed("r_w1", responses::message("Still broken.")),
                    responses::completed(
                        "r_v1",
                        responses::message(r#"{"passed":false,"summary":"still failing"}"#),
                    ),
                    responses::completed("r_p1", responses::message("Sub-run incomplete.")),
                ];
                for body in scripted_bodies {
                    let (sock, _) = responses::accept_with(&listener, &dir_json).await;
                    responses::reply(sock, "200 OK", "text/event-stream", &body).await;
                }
                listener
            });

            run_turn_to_completion(&ctx, &conv.id, "run unverified delegate").await;
            let listener = gw_unverified.await.expect("gw_unverified");
            assert!(
                !root.join("unverified.txt").exists(),
                "unverified sub-run edits MUST NOT merge into user workspace"
            );

            // Case B: Sub-run passes verifier, `.git/index.lock` causes merge Failed -> worktree preserved!
            let root_for_lock = root.clone();
            let gw_failed_merge = tokio::spawn(async move {
                let dir_json = responses::directory(&[DEFAULT_MODEL_ID]);
                for idx in 0..5 {
                    let (sock, _) = responses::accept_with(&listener, &dir_json).await;
                    let body = match idx {
                        0 => responses::tool_call(
                            "c_del_2",
                            "delegate",
                            r#"{"role":"software_engineer","task":"write feature","acceptance_criteria":"ok"}"#,
                        ),
                        1 => responses::tool_call(
                            "c_w_ok",
                            "write",
                            r#"{"path":"verified_locked.txt","content":"precious work\n"}"#,
                        ),
                        2 => responses::completed("r_wok", responses::message("Done.")),
                        3 => {
                            fs::write(root_for_lock.join(".git/index.lock"), "locked")
                                .expect("lock");
                            responses::completed(
                                "r_vok",
                                responses::message(r#"{"passed":true,"summary":"verified"}"#),
                            )
                        }
                        _ => responses::completed(
                            "r_p2",
                            responses::message("Reported merge failure."),
                        ),
                    };
                    responses::reply(sock, "200 OK", "text/event-stream", &body).await;
                }
                listener
            });

            run_turn_to_completion(&ctx, &conv.id, "run merge-fail delegate").await;
            let listener = gw_failed_merge.await.expect("gw_failed_merge");
            fs::remove_file(root.join(".git/index.lock")).expect("unlock");

            let wt_root = data_dir.join("worktrees");
            let preserved_wts: Vec<_> = fs::read_dir(&wt_root)
                .expect("read worktrees dir")
                .filter_map(Result::ok)
                .map(|e| e.path())
                .collect();
            assert_eq!(
                preserved_wts.len(),
                1,
                "failed merge must preserve unmerged sub-run worktree on disk"
            );
            assert_eq!(
                fs::read_to_string(preserved_wts[0].join("verified_locked.txt"))
                    .expect("preserved file"),
                "precious work\n"
            );
            git(
                &root,
                &[
                    "worktree",
                    "remove",
                    "--force",
                    preserved_wts[0].to_str().expect("utf8"),
                ],
            );

            // Case C: Cancel mid-sub-run -> worktree cleaned up cleanly!
            let subrun_entered = Arc::new(Notify::new());
            let subrun_entered_gw = Arc::clone(&subrun_entered);
            let _gw_cancel = tokio::spawn(async move {
                let dir_json = responses::directory(&[DEFAULT_MODEL_ID]);
                let (s0, _) = responses::accept_with(&listener, &dir_json).await;
                let del_call = responses::tool_call(
                    "c_del_cancel",
                    "delegate",
                    r#"{"role":"software_engineer","task":"cancel test","acceptance_criteria":"ok"}"#,
                );
                responses::reply(s0, "200 OK", "text/event-stream", &del_call).await;

                let (_s1_held, _) = responses::accept_with(&listener, &dir_json).await;
                subrun_entered_gw.notify_one();
                std::future::pending::<()>().await;
            });

            let sink_noop: Arc<dyn EventSink> = Arc::new(|_| {});
            let started = ctx
                .send_message(send_req(&conv.id, "cancel mid delegate"), sink_noop)
                .expect("start turn");
            subrun_entered.notified().await;
            assert_eq!(
                fs::read_dir(&wt_root).expect("wt dir").count(),
                1,
                "isolated worktree allocated while sub-run active"
            );
            assert!(ctx.cancel_run(&started.run_id));

            for _ in 0..40 {
                if fs::read_dir(&wt_root).expect("wt dir").count() == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert_eq!(
                fs::read_dir(&wt_root).expect("wt dir").count(),
                0,
                "sub-run worktree must be cleaned up when parent run is cancelled"
            );
        });
}

#[test]
fn sqlite_swr_catalog_persistence_survives_restart_under_1ms_and_persists_bg_refresh() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(async {
            let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind1");
            let addr1 = listener1.local_addr().expect("addr1");
            let gw1 = tokio::spawn(async move {
                let (sock, req) = responses::read(&listener1).await;
                assert!(req.line.starts_with("GET /v1/models "));
                let body = json!({
                    "object": "list",
                    "data": [{
                        "id": DEFAULT_MODEL_ID,
                        "object": "model",
                        "owned_by": "noexp",
                        "display_name": "Boot1 Persisted Spec"
                    }]
                })
                .to_string();
                responses::reply(sock, "200 OK", "application/json", &body).await;
            });

            let dir = tempfile::tempdir().expect("dir");
            let data_dir = dir.path().join("data");
            {
                let ctx1 = support::context(&data_dir, addr1, "sk-sqlite-swr");
                let synced = ctx1.sync_gateway_models().await.expect("sync boot 1");
                assert_eq!(synced.len(), 1);
                assert_eq!(synced[0].name, "Boot1 Persisted Spec");
            }
            gw1.await.expect("gw1 done");

            // Boot 2: fresh AppContext + fresh HttpModelClient against slow (150ms) upstream
            let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind2");
            let addr2 = listener2.local_addr().expect("addr2");
            let bg_hits = Arc::new(AtomicUsize::new(0));
            let bg_hits_gw = Arc::clone(&bg_hits);
            let gw2 = tokio::spawn(async move {
                let (sock, req) = responses::read(&listener2).await;
                assert!(req.line.starts_with("GET /v1/models "));
                tokio::time::sleep(Duration::from_millis(150)).await;
                let body = json!({
                    "object": "list",
                    "data": [
                        {"id": DEFAULT_MODEL_ID, "object": "model", "owned_by": "noexp", "display_name": "Boot2 Refreshed Spec"},
                        {"id": "gpt-6-sol", "object": "model", "owned_by": "noexp", "display_name": "GPT-6 Sol"}
                    ]
                })
                .to_string();
                responses::reply(sock, "200 OK", "application/json", &body).await;
                bg_hits_gw.fetch_add(1, Ordering::SeqCst);
            });

            let ctx2 = support::open(&data_dir, addr2);
            let cfg2 = ctx2.store.get_config().expect("stored cfg");
            let t_restart = Instant::now();
            let first_hit = ctx2
                .model_client
                .model_spec(&cfg2, DEFAULT_MODEL_ID, false)
                .await
                .expect("warm hit from SQLite on restart");
            let first_hit_ms = t_restart.elapsed().as_secs_f64() * 1000.0;
            assert!(
                first_hit_ms < 25.0,
                "restart SQLite SWR hydration must not wait on 150ms /v1/models (got {first_hit_ms:.3} ms)"
            );
            assert_eq!(first_hit.name, "Boot1 Persisted Spec");

            // Warm in-memory repeat after SQLite hydration is strictly < 1 ms
            let t_warm = Instant::now();
            for _ in 0..500 {
                let spec = ctx2
                    .model_client
                    .model_spec(&cfg2, DEFAULT_MODEL_ID, false)
                    .await
                    .expect("warm spec");
                assert_eq!(spec.id, DEFAULT_MODEL_ID);
            }
            let warm_avg_ms = t_warm.elapsed().as_secs_f64() * 1000.0 / 500.0;
            assert!(
                warm_avg_ms < 1.0,
                "warm catalog hit after restart must be < 1 ms (got {warm_avg_ms:.4} ms)"
            );

            // Background SWR refresh completes and persists updated specs back to SQLite!
            gw2.await.expect("gw2 background refresh served");
            for _ in 0..40 {
                if ctx2
                    .store
                    .load_model_catalog_cache()
                    .expect("load sqlite")
                    .iter()
                    .any(|m| m.id == "gpt-6-sol")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(bg_hits.load(Ordering::SeqCst), 1);
            let persisted = ctx2.store.load_model_catalog_cache().expect("load sqlite");
            assert_eq!(persisted.len(), 2);
            assert_eq!(persisted[0].name, "Boot2 Refreshed Spec");
            assert_eq!(persisted[1].id, "gpt-6-sol");
        });
}
