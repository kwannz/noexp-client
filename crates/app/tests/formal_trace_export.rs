//! 职责：驱动真实 `EventReplayLog`、`SqliteStore` 终态前刷盘栅栏与 `LazyTurnCheckpoint`/Git 检查点回滚，导出 `EventReplayDelivery.tla` 与 `LazyCheckpointVsEdits.tla` 运行时状态轨迹。
//! 边界与依赖：归属 `crates/app/tests/` 独立集成测试，仅使用临时目录、真实 `git` 仓库与 `app`/`store`/`drivers`/`kernel` 生产实现。
//! 核心不变量/约束：终态 `Done` 发出前 SQLite 消息内容必须 100% 刷盘；纯问答 `0` 次检查点，变异回合至多 `1` 次检查点且回滚逐字节还原脏工作树与暂存索引。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use app::event_log::EVENT_REPLAY_BUFFER_CAPACITY;
use app::pi::{should_materialize_turn_checkpoint, LazyTurnCheckpoint};
use app::EventReplayLog;
use drivers::workspace_git::{create_turn_checkpoint, rollback_checkpoint};
use kernel::pi::{evaluate_tool_gate_core, BeforeToolCallRequest, PiBridgeOp, ToolGateSignal};
use kernel::run_phase_core::{
    ConsumerApplyOutcome, EmittedCoreEvent, ProducerAction, RunConsumerCore, RunSequencerCore,
};
use kernel::{
    sha256_hex, MessageNode, MessageRole, RunDeltaPayload, RunDonePayload, RunEvent, RunPhase,
    RunPhasePayload, DEFAULT_MODEL_ID,
};
use serde::Serialize;
use serde_json::{json, Value};
use store::SqliteStore;

fn resolve_trace_dir() -> (Option<tempfile::TempDir>, PathBuf) {
    if let Some(dir) = std::env::var_os("NOEXP_FORMAL_TRACE_DIR") {
        let path = PathBuf::from(dir);
        fs::create_dir_all(&path).expect("create NOEXP_FORMAL_TRACE_DIR");
        (None, path)
    } else {
        let tmp = tempfile::tempdir().expect("temp trace dir");
        let path = tmp.path().to_path_buf();
        (Some(tmp), path)
    }
}

fn write_json_trace(out_dir: &Path, file_name: &str, payload: &Value) {
    let path = out_dir.join(file_name);
    fs::write(
        &path,
        serde_json::to_string_pretty(payload).expect("serialize trace"),
    )
    .expect("write trace");
    let read_back: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read trace")).expect("parse trace");
    assert!(read_back["steps"].as_array().expect("steps").len() >= 4);
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RingEntry {
    stream_id: u64,
    seq: u64,
    kind: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventReplayState {
    produced_seq: u64,
    streamed_chunks: usize,
    persisted_chunks: usize,
    flushed_before_terminal: bool,
    producer_closed: bool,
    head_stream_id: u64,
    ring: Vec<RingEntry>,
    client_seq: u64,
    client_stream_id: u64,
    client_terminal: bool,
    client_needs_resync: bool,
    reloaded_chunks: usize,
}

#[derive(Debug, Clone, Serialize)]
struct EventReplayStep {
    action: &'static str,
    state: EventReplayState,
}

struct EventReplayHarness {
    store: SqliteStore,
    conv_id: String,
    asst_msg_id: String,
    run_id: String,
    ring_cap: usize,
    log: EventReplayLog,
    prod_core: RunSequencerCore,
    cons_core: RunConsumerCore,
    chunks: Vec<String>,
    persisted_chunks: usize,
    flushed_before_terminal: bool,
    ring_mirror: Vec<RingEntry>,
    client_stream_id: u64,
    client_needs_resync: bool,
    reloaded_chunks: usize,
    steps: Vec<EventReplayStep>,
}

impl EventReplayHarness {
    fn new(dir: &Path, run_id: &str, ring_cap: usize) -> Self {
        let store = SqliteStore::open(&dir.join("formal.sqlite")).expect("open sqlite");
        let conv = store
            .create_conversation(
                Some("Formal Event Replay".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conversation");
        let user_id = format!("u-{run_id}");
        let asst_id = format!("a-{run_id}");
        store
            .insert_message_node(&MessageNode {
                id: user_id.clone(),
                conversation_id: conv.id.clone(),
                parent_id: None,
                children_ids: Vec::new(),
                active_child_id: None,
                role: MessageRole::User,
                model: None,
                bot_id: None,
                content: "verify formal replay".into(),
                reasoning: None,
                reasoning_duration_ms: None,
                muted_from_context: false,
                token_count: 0,
                attachments: Vec::new(),
                token_usage: None,
                created_at: "2026-12-04T20:00:00Z".into(),
            })
            .expect("insert user message");
        store
            .insert_message_node(&MessageNode {
                id: asst_id.clone(),
                conversation_id: conv.id.clone(),
                parent_id: Some(user_id),
                children_ids: Vec::new(),
                active_child_id: None,
                role: MessageRole::Assistant,
                model: Some(DEFAULT_MODEL_ID.into()),
                bot_id: None,
                content: String::new(),
                reasoning: None,
                reasoning_duration_ms: None,
                muted_from_context: false,
                token_count: 0,
                attachments: Vec::new(),
                token_usage: None,
                created_at: "2026-12-04T20:00:01Z".into(),
            })
            .expect("insert assistant placeholder");

        let mut h = Self {
            store,
            conv_id: conv.id,
            asst_msg_id: asst_id,
            run_id: run_id.into(),
            ring_cap,
            log: EventReplayLog::new(),
            prod_core: RunSequencerCore::new(),
            cons_core: RunConsumerCore::new(),
            chunks: Vec::new(),
            persisted_chunks: 0,
            flushed_before_terminal: false,
            ring_mirror: Vec::new(),
            client_stream_id: 0,
            client_needs_resync: false,
            reloaded_chunks: 0,
            steps: Vec::new(),
        };
        h.record("Init");
        h
    }

    fn push_ring(&mut self, stream_id: u64, seq: u64, kind: &'static str) {
        if self.ring_mirror.len() >= self.ring_cap {
            self.ring_mirror.remove(0);
        }
        self.ring_mirror.push(RingEntry {
            stream_id,
            seq,
            kind,
        });
    }

    fn count_persisted_chunks_in_sqlite(&self) -> usize {
        let tree = self.store.get_tree_view(&self.conv_id).expect("tree view");
        let content = &tree
            .nodes
            .get(&self.asst_msg_id)
            .expect("asst node")
            .content;
        if content.is_empty() {
            0
        } else {
            content.matches("chunk-").count()
        }
    }

    fn record(&mut self, action: &'static str) {
        let head_sid = self.ring_mirror.last().map_or(0, |e| e.stream_id);
        let state = EventReplayState {
            produced_seq: self.prod_core.next_seq.saturating_sub(1),
            streamed_chunks: self.chunks.len(),
            persisted_chunks: self.persisted_chunks,
            flushed_before_terminal: self.flushed_before_terminal,
            producer_closed: self.prod_core.closed,
            head_stream_id: head_sid,
            ring: self.ring_mirror.clone(),
            client_seq: self.cons_core.last_seq,
            client_stream_id: self.client_stream_id,
            client_terminal: self.cons_core.terminal,
            client_needs_resync: self.client_needs_resync,
            reloaded_chunks: self.reloaded_chunks,
        };
        self.steps.push(EventReplayStep { action, state });
    }

    fn emit_delta(&mut self) {
        let idx = self.chunks.len() + 1;
        let (Some(EmittedCoreEvent::Stream(seq)), _) =
            self.prod_core.step(ProducerAction::EmitStream)
        else {
            panic!("expected stream seq");
        };
        let chunk = format!("chunk-{idx};");
        self.chunks.push(chunk.clone());
        let ev = RunEvent::Delta(RunDeltaPayload {
            run_id: self.run_id.clone(),
            conversation_id: self.conv_id.clone(),
            message_id: self.asst_msg_id.clone(),
            delta: chunk,
            seq: Some(seq),
        });
        assert!(!ev.is_terminal_event());
        let published = self.log.publish(ev);
        self.push_ring(published.stream_id, seq, "delta");
        self.record("EmitDelta");
    }

    fn background_persist_one(&mut self) {
        assert!(self.persisted_chunks < self.chunks.len());
        self.persisted_chunks += 1;
        let prefix: String = self.chunks[..self.persisted_chunks].concat();
        self.store
            .update_message_content_and_usage(&self.asst_msg_id, &prefix, None, None)
            .expect("background sqlite persist");
        assert_eq!(
            self.count_persisted_chunks_in_sqlite(),
            self.persisted_chunks
        );
        self.record("BackgroundPersist");
    }

    fn flush_before_terminal(&mut self) {
        let full: String = self.chunks.concat();
        self.store
            .update_message_content_and_usage(&self.asst_msg_id, &full, None, None)
            .expect("flush before terminal");
        self.persisted_chunks = self.count_persisted_chunks_in_sqlite();
        assert_eq!(self.persisted_chunks, self.chunks.len());
        self.flushed_before_terminal = true;
        self.record("FlushBeforeTerminal");
    }

    fn emit_terminal_done(&mut self) {
        assert!(self.flushed_before_terminal);
        let (
            Some(EmittedCoreEvent::Phase(s1, RunPhase::Completed, true)),
            Some(EmittedCoreEvent::Done(s2)),
        ) = self.prod_core.step(ProducerAction::FinishCompleted)
        else {
            panic!("expected completed phase + done");
        };
        let phase_ev = RunEvent::Phase(RunPhasePayload {
            run_id: self.run_id.clone(),
            conversation_id: self.conv_id.clone(),
            message_id: self.asst_msg_id.clone(),
            phase: RunPhase::Completed,
            detail: None,
            seq: Some(s1),
            terminal: true,
        });
        let budget = self
            .store
            .get_token_budget(&self.conv_id)
            .expect("token budget");
        let done_ev = RunEvent::Done(RunDonePayload {
            run_id: self.run_id.clone(),
            conversation_id: self.conv_id.clone(),
            message_id: self.asst_msg_id.clone(),
            usage: None,
            budget,
            reasoning_duration_ms: None,
            grounding_warnings: Vec::new(),
            seq: Some(s2),
            terminal: true,
        });
        assert!(phase_ev.is_terminal_event());
        assert!(done_ev.is_terminal_event());
        let pub1 = self.log.publish(phase_ev);
        let pub2 = self.log.publish(done_ev);
        self.push_ring(pub1.stream_id, s1, "phase_completed");
        self.push_ring(pub2.stream_id, s2, "done");
        self.record("EmitTerminalDone");
    }

    fn client_deliver_live_by_seq(&mut self, target_seq: u64) {
        let entry = self
            .ring_mirror
            .iter()
            .find(|e| e.seq == target_seq)
            .cloned()
            .expect("target event in ring");
        let core_ev = match entry.kind {
            "delta" => EmittedCoreEvent::Stream(entry.seq),
            "phase_completed" => EmittedCoreEvent::Phase(entry.seq, RunPhase::Completed, true),
            _ => EmittedCoreEvent::Done(entry.seq),
        };
        match self.cons_core.apply(core_ev) {
            ConsumerApplyOutcome::Applied => {
                self.client_stream_id = entry.stream_id;
                if self.cons_core.terminal {
                    self.reloaded_chunks = self.count_persisted_chunks_in_sqlite();
                }
            }
            ConsumerApplyOutcome::Gap(_, _) => {
                self.client_needs_resync = true;
            }
            ConsumerApplyOutcome::DuplicateOrStale
            | ConsumerApplyOutcome::RejectedAfterTerminal => {}
        }
        self.record("ClientDeliverLive");
    }

    fn client_replay_from_ring(&mut self) {
        let batch = self
            .log
            .replay(Some(&self.run_id), Some(self.cons_core.last_seq), None);
        let window_continuous = !self.ring_mirror.is_empty()
            && self.cons_core.last_seq <= self.ring_mirror.last().expect("last").seq
            && self.cons_core.last_seq + 1 >= self.ring_mirror[0].seq;

        if !batch.resync_required && window_continuous {
            for ev in &batch.events {
                let seq = ev.event.seq().expect("sequenced event");
                if seq <= self.cons_core.last_seq {
                    continue;
                }
                let core_ev = match &ev.event {
                    RunEvent::Delta(_) => EmittedCoreEvent::Stream(seq),
                    RunEvent::Phase(p) => EmittedCoreEvent::Phase(seq, p.phase, p.terminal),
                    RunEvent::Done(_) => EmittedCoreEvent::Done(seq),
                    _ => panic!("unexpected replay event"),
                };
                assert_eq!(self.cons_core.apply(core_ev), ConsumerApplyOutcome::Applied);
                self.client_stream_id = ev.stream_id;
            }
            self.client_needs_resync = false;
            if self.cons_core.terminal {
                self.reloaded_chunks = self.count_persisted_chunks_in_sqlite();
            }
        } else {
            self.client_needs_resync = true;
        }
        self.record("ClientReplayFromRing");
    }

    fn client_full_snapshot_resync(&mut self) {
        assert!(self.client_needs_resync);
        let prod_seq = self.prod_core.next_seq.saturating_sub(1);
        let head_sid = self.ring_mirror.last().map_or(0, |e| e.stream_id);
        self.cons_core.last_seq = prod_seq;
        self.client_stream_id = head_sid;
        self.cons_core.terminal = self.prod_core.closed;
        if self.prod_core.closed {
            self.cons_core.phase = RunPhase::Completed;
            self.reloaded_chunks = self.count_persisted_chunks_in_sqlite();
        } else {
            self.reloaded_chunks = self.chunks.len();
        }
        self.client_needs_resync = false;
        self.record("ClientFullSnapshotResync");
    }

    fn client_reload_after_done(&mut self) {
        assert!(self.cons_core.terminal);
        self.reloaded_chunks = self.count_persisted_chunks_in_sqlite();
        self.record("ClientReloadAfterDone");
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = ProcessCommand::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Formal",
            "-c",
            "user.email=formal@example.com",
        ])
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LazyCpState {
    head_commit: u64,
    initial_head_commit: u64,
    index_ver: u64,
    worktree_ver: u64,
    pre_mutation_worktree_ver: u64,
    pre_mutation_index_ver: u64,
    cp_state: &'static str,
    cp_snapshot_worktree_ver: u64,
    cp_snapshot_index_ver: u64,
    cp_count: u64,
    turn_mutated: bool,
    step: u64,
    turn_phase: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct LazyCpStep {
    action: &'static str,
    state: LazyCpState,
}

struct VersionInterner {
    map: HashMap<String, u64>,
    next_id: u64,
}

impl VersionInterner {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            next_id: 1,
        }
    }

    fn intern(&mut self, digest: String, bump_by: u64) -> u64 {
        if let Some(&id) = self.map.get(&digest) {
            return id;
        }
        let assigned = if self.map.is_empty() {
            1
        } else {
            self.next_id + bump_by.saturating_sub(1)
        };
        self.next_id = assigned + 1;
        self.map.insert(digest, assigned);
        assigned
    }
}

fn hash_worktree(root: &Path) -> String {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for item in fs::read_dir(root).expect("read_dir") {
        let entry = item.expect("dir entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        if entry.path().is_file() {
            entries.push((name, fs::read(entry.path()).expect("read worktree file")));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut acc = Vec::new();
    for (name, bytes) in entries {
        acc.extend_from_slice(name.as_bytes());
        acc.push(0);
        acc.extend_from_slice(&bytes);
        acc.push(0xff);
    }
    sha256_hex(&acc)
}

fn hash_git_index(root: &Path) -> String {
    sha256_hex(&fs::read(root.join(".git/index")).expect("read .git/index"))
}

#[test]
fn export_event_replay_and_flush_before_terminal_traces() {
    let (_guard, out_dir) = resolve_trace_dir();

    // Verify fail-closed pure gate core hook directly in integration test context.
    assert_eq!(
        evaluate_tool_gate_core(ToolGateSignal::BridgeTimeout),
        (false, false)
    );
    assert_eq!(
        evaluate_tool_gate_core(ToolGateSignal::PolicyAllowed {
            plan_mode: true,
            mutating_tool: true,
        }),
        (false, false)
    );

    // 1. Real 8,192-entry EventReplayLog ring eviction check (`resync_required == true` once evicted).
    {
        let real_log = EventReplayLog::new();
        for seq in 1..=(EVENT_REPLAY_BUFFER_CAPACITY as u64 + 3) {
            real_log.publish(RunEvent::Delta(RunDeltaPayload {
                run_id: "run-cap-8192".into(),
                conversation_id: "c-cap".into(),
                message_id: "m-cap".into(),
                delta: "x".into(),
                seq: Some(seq),
            }));
        }
        let evicted = real_log.replay(Some("run-cap-8192"), Some(1), None);
        assert!(
            evicted.resync_required,
            "evicted seq=2 beyond EVENT_REPLAY_BUFFER_CAPACITY must demand resync"
        );
        let retained = real_log.replay(
            Some("run-cap-8192"),
            Some(EVENT_REPLAY_BUFFER_CAPACITY as u64),
            None,
        );
        assert!(!retained.resync_required);
        assert_eq!(retained.events.len(), 3);
    }

    // Trace 1: Live delivery + background partial flush + FlushBeforeTerminal barrier + immediate reload after Done.
    {
        let dir = tempfile::tempdir().expect("t1");
        let mut h = EventReplayHarness::new(dir.path(), "run-formal-1", 8);
        h.emit_delta();
        h.emit_delta();
        h.client_deliver_live_by_seq(1);
        h.background_persist_one();
        h.emit_delta();
        h.emit_delta();
        h.client_deliver_live_by_seq(2);
        h.flush_before_terminal();
        h.emit_terminal_done();
        h.client_deliver_live_by_seq(3);
        h.client_deliver_live_by_seq(4);
        h.client_deliver_live_by_seq(5);
        h.client_deliver_live_by_seq(6);
        h.client_reload_after_done();
        assert_eq!(h.reloaded_chunks, 4);
        write_json_trace(
            &out_dir,
            "event_replay_live_and_flush_barrier.json",
            &json!({
                "protocol": "EventReplayDelivery",
                "scenario": "event_replay_live_and_flush_barrier",
                "constants": { "RingCap": 8, "MaxChunks": 4 },
                "steps": h.steps,
            }),
        );
    }

    // Trace 2: SSE drop gap (`seq=2,3` missed, `seq=4` triggers gap) -> `EventReplayLog::replay` fills gap -> FlushBeforeTerminal -> Done.
    {
        let dir = tempfile::tempdir().expect("t2");
        let mut h = EventReplayHarness::new(dir.path(), "run-formal-2", 8);
        h.emit_delta();
        h.emit_delta();
        h.emit_delta();
        h.emit_delta();
        h.client_deliver_live_by_seq(1);
        // Deliver seq=4 out of order -> triggers Gap { expected: 2, received: 4 }.
        h.client_deliver_live_by_seq(4);
        assert!(h.client_needs_resync);
        h.client_replay_from_ring();
        assert!(!h.client_needs_resync);
        assert_eq!(h.cons_core.last_seq, 4);
        h.flush_before_terminal();
        h.emit_terminal_done();
        h.client_replay_from_ring();
        assert!(h.cons_core.terminal);
        assert_eq!(h.reloaded_chunks, 4);
        write_json_trace(
            &out_dir,
            "event_replay_sse_gap_and_ring_recovery.json",
            &json!({
                "protocol": "EventReplayDelivery",
                "scenario": "event_replay_sse_gap_and_ring_recovery",
                "constants": { "RingCap": 8, "MaxChunks": 4 },
                "steps": h.steps,
            }),
        );
    }

    // Trace 3: Bounded ring eviction (`RingCap = 3`) -> replay marks resync -> FullSnapshotResync -> FlushBeforeTerminal -> Done.
    {
        let dir = tempfile::tempdir().expect("t3");
        let mut h = EventReplayHarness::new(dir.path(), "run-formal-3", 3);
        h.emit_delta();
        h.client_deliver_live_by_seq(1);
        h.emit_delta();
        h.emit_delta();
        h.emit_delta();
        h.emit_delta();
        // Ring holds seq 3..=5, so seq=2 was evicted for client at seq=1.
        h.client_replay_from_ring();
        assert!(h.client_needs_resync);
        h.client_full_snapshot_resync();
        assert!(!h.client_needs_resync);
        assert_eq!(h.cons_core.last_seq, 5);
        h.flush_before_terminal();
        h.emit_terminal_done();
        h.client_replay_from_ring();
        h.client_reload_after_done();
        assert_eq!(h.reloaded_chunks, 5);
        write_json_trace(
            &out_dir,
            "event_replay_ring_eviction_full_resync.json",
            &json!({
                "protocol": "EventReplayDelivery",
                "scenario": "event_replay_ring_eviction_full_resync",
                "constants": { "RingCap": 3, "MaxChunks": 5 },
                "steps": h.steps,
            }),
        );
    }
}

#[test]
fn export_lazy_checkpoint_vs_edits_runtime_traces() {
    let (_guard, out_dir) = resolve_trace_dir();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio rt");

    // Trace 4: Pure Q&A / read-only tools with concurrent user edits -> 0 Git checkpoints created.
    {
        let dir = tempfile::tempdir().expect("cp_qa");
        let root = dir.path().join("repo");
        fs::create_dir(&root).expect("mkdir repo");
        git(&root, &["init", "-b", "main"]);
        fs::write(root.join("doc.md"), "v1\n").expect("seed doc");
        git(&root, &["add", "doc.md"]);
        git(&root, &["commit", "-m", "seed"]);

        let mut head_ids = VersionInterner::new();
        let mut wt_ids = VersionInterner::new();
        let mut idx_ids = VersionInterner::new();

        let init_head = head_ids.intern(git(&root, &["rev-parse", "HEAD"]), 1);
        let mut wt_ver = wt_ids.intern(hash_worktree(&root), 1);
        let mut idx_ver = idx_ids.intern(hash_git_index(&root), 1);
        let mut pre_wt = wt_ver;
        let pre_idx = idx_ver;
        let mut step = 0u64;
        let mut steps = vec![LazyCpStep {
            action: "Init",
            state: LazyCpState {
                head_commit: init_head,
                initial_head_commit: init_head,
                index_ver: idx_ver,
                worktree_ver: wt_ver,
                pre_mutation_worktree_ver: pre_wt,
                pre_mutation_index_ver: pre_idx,
                cp_state: "unneeded",
                cp_snapshot_worktree_ver: 0,
                cp_snapshot_index_ver: 0,
                cp_count: 0,
                turn_mutated: false,
                step,
                turn_phase: "running",
            },
        }];

        // User edits worktree before any mutation.
        fs::write(root.join("doc.md"), "user-dirty-qa\n").expect("user edit");
        wt_ver = wt_ids.intern(hash_worktree(&root), 1);
        pre_wt = wt_ver;
        step += 1;
        steps.push(LazyCpStep {
            action: "UserEditBeforeMutation",
            state: LazyCpState {
                worktree_ver: wt_ver,
                pre_mutation_worktree_ver: pre_wt,
                step,
                ..steps.last().expect("prev").state.clone()
            },
        });

        for ro_tool in ["read", "grep", "remember", "ego_browser_run"] {
            let req: BeforeToolCallRequest =
                serde_json::from_value(json!({ "toolName": ro_tool, "input": {} }))
                    .expect("parse req");
            assert!(
                !should_materialize_turn_checkpoint(PiBridgeOp::BeforeToolCall, &req),
                "read-only tool {ro_tool} must not materialize checkpoint"
            );
            step += 1;
            steps.push(LazyCpStep {
                action: "ReadOnlyToolCall",
                state: LazyCpState {
                    step,
                    ..steps.last().expect("prev").state.clone()
                },
            });
        }

        idx_ver = idx_ids.intern(hash_git_index(&root), 1);
        assert_eq!(idx_ver, pre_idx);
        steps.push(LazyCpStep {
            action: "CompleteTurn",
            state: LazyCpState {
                turn_phase: "completed",
                ..steps.last().expect("prev").state.clone()
            },
        });

        write_json_trace(
            &out_dir,
            "lazy_checkpoint_pure_qa_zero_checkpoints.json",
            &json!({
                "protocol": "LazyCheckpointVsEdits",
                "scenario": "lazy_checkpoint_pure_qa_zero_checkpoints",
                "constants": { "MaxSteps": 6 },
                "steps": steps,
            }),
        );
    }

    // Trace 5: User staged + unstaged + untracked edits -> read -> edit + bash -> real Git checkpoint + exact rollback fidelity!
    {
        let dir = tempfile::tempdir().expect("cp_mut");
        let root = dir.path().join("repo");
        fs::create_dir(&root).expect("mkdir repo");
        git(&root, &["init", "-b", "main"]);
        fs::write(root.join("a.txt"), "base-a\n").expect("a");
        fs::write(root.join("staged.txt"), "base-s\n").expect("s");
        git(&root, &["add", "a.txt", "staged.txt"]);
        git(&root, &["commit", "-m", "seed"]);

        let mut head_ids = VersionInterner::new();
        let mut wt_ids = VersionInterner::new();
        let mut idx_ids = VersionInterner::new();

        let init_head = head_ids.intern(git(&root, &["rev-parse", "HEAD"]), 1);
        let mut wt_ver = wt_ids.intern(hash_worktree(&root), 1);
        let mut idx_ver = idx_ids.intern(hash_git_index(&root), 1);
        let mut pre_wt = wt_ver;
        let mut pre_idx = idx_ver;
        let mut cp_enum = LazyTurnCheckpoint::Unneeded;
        let mut cp_wt_ver = 0u64;
        let mut cp_idx_ver = 0u64;
        let mut cp_count = 0u64;
        let mut step = 0u64;

        let mut steps = vec![LazyCpStep {
            action: "Init",
            state: LazyCpState {
                head_commit: init_head,
                initial_head_commit: init_head,
                index_ver: idx_ver,
                worktree_ver: wt_ver,
                pre_mutation_worktree_ver: pre_wt,
                pre_mutation_index_ver: pre_idx,
                cp_state: "unneeded",
                cp_snapshot_worktree_ver: 0,
                cp_snapshot_index_ver: 0,
                cp_count: 0,
                turn_mutated: false,
                step,
                turn_phase: "running",
            },
        }];

        // 1. User stages an index update AND leaves a.txt equal in worktree? Wait: staging changes both worktree & index if written, so stage from index-only `git update-index` or stage first then edit!
        // First: user edits unstaged `a.txt` + untracked `user_notes.txt` (`UserEditBeforeMutation`).
        fs::write(root.join("a.txt"), "user-dirty-before-agent\n").expect("dirty a");
        fs::write(root.join("user_notes.txt"), "keep-my-untracked-notes\n").expect("untracked");
        wt_ver = wt_ids.intern(hash_worktree(&root), 1);
        pre_wt = wt_ver;
        step += 1;
        steps.push(LazyCpStep {
            action: "UserEditBeforeMutation",
            state: LazyCpState {
                worktree_ver: wt_ver,
                pre_mutation_worktree_ver: pre_wt,
                step,
                ..steps.last().expect("prev").state.clone()
            },
        });

        // 2. User stages `staged.txt` in index without changing working-tree bytes (`git add` after writing? No, `git hash-object -w` + `git update-index --cacheinfo` updates ONLY `.git/index` cleanly!).
        let blob_sha = git(&root, &["hash-object", "-w", "a.txt"]);
        git(
            &root,
            &[
                "update-index",
                "--cacheinfo",
                &format!("100644,{blob_sha},staged.txt"),
            ],
        );
        idx_ver = idx_ids.intern(hash_git_index(&root), 1);
        pre_idx = idx_ver;
        step += 1;
        steps.push(LazyCpStep {
            action: "UserStageBeforeMutation",
            state: LazyCpState {
                index_ver: idx_ver,
                pre_mutation_index_ver: pre_idx,
                step,
                ..steps.last().expect("prev").state.clone()
            },
        });

        // 3. Read-only `read` tool -> 0 checkpoints.
        let read_req: BeforeToolCallRequest =
            serde_json::from_value(json!({"toolName": "read", "input": {"path": "a.txt"}}))
                .expect("read req");
        assert!(!should_materialize_turn_checkpoint(
            PiBridgeOp::BeforeToolCall,
            &read_req
        ));
        step += 1;
        steps.push(LazyCpStep {
            action: "ReadOnlyToolCall",
            state: LazyCpState {
                step,
                ..steps.last().expect("prev").state.clone()
            },
        });

        let root_str = root.to_str().expect("utf8 path");

        // 4. First mutating tool (`edit`) -> materializes real Git checkpoint BEFORE mutating worktree!
        let edit_req: BeforeToolCallRequest =
            serde_json::from_value(json!({"toolName": "edit", "input": {"path": "a.txt"}}))
                .expect("edit req");
        assert!(should_materialize_turn_checkpoint(
            PiBridgeOp::BeforeToolCall,
            &edit_req
        ));
        if matches!(cp_enum, LazyTurnCheckpoint::Unneeded) {
            let cp = rt
                .block_on(create_turn_checkpoint("conv-formal", root_str, 1, "Turn 1"))
                .expect("create_turn_checkpoint");
            cp_enum = LazyTurnCheckpoint::Created(cp.snapshot_ref);
            cp_wt_ver = wt_ver;
            cp_idx_ver = idx_ver;
            cp_count += 1;
        }
        // Now agent mutates worktree.
        fs::write(root.join("a.txt"), "agent-mutated-1\n").expect("agent edit");
        fs::remove_file(root.join("user_notes.txt")).expect("agent removed untracked");
        wt_ver = wt_ids.intern(hash_worktree(&root), 10);
        let head_now = head_ids.intern(git(&root, &["rev-parse", "HEAD"]), 1);
        idx_ver = idx_ids.intern(hash_git_index(&root), 1);
        step += 1;
        steps.push(LazyCpStep {
            action: "MutatingToolCall",
            state: LazyCpState {
                head_commit: head_now,
                initial_head_commit: init_head,
                index_ver: idx_ver,
                worktree_ver: wt_ver,
                pre_mutation_worktree_ver: pre_wt,
                pre_mutation_index_ver: pre_idx,
                cp_state: "created",
                cp_snapshot_worktree_ver: cp_wt_ver,
                cp_snapshot_index_ver: cp_idx_ver,
                cp_count,
                turn_mutated: true,
                step,
                turn_phase: "running",
            },
        });

        // 5. Second mutating tool (`bash`) -> reuses existing LazyTurnCheckpoint::Created (`cp_count` stays 1!).
        let bash_req: BeforeToolCallRequest = serde_json::from_value(
            json!({"toolName": "bash", "input": {"command": "touch gen.tmp"}}),
        )
        .expect("bash req");
        assert!(should_materialize_turn_checkpoint(
            PiBridgeOp::BeforeToolCall,
            &bash_req
        ));
        if matches!(cp_enum, LazyTurnCheckpoint::Unneeded) {
            cp_count += 1;
        }
        fs::write(root.join("agent_extra.txt"), "extra-noise\n").expect("agent extra");
        wt_ver = wt_ids.intern(hash_worktree(&root), 10);
        step += 1;
        steps.push(LazyCpStep {
            action: "MutatingToolCall",
            state: LazyCpState {
                worktree_ver: wt_ver,
                cp_count,
                step,
                ..steps.last().expect("prev").state.clone()
            },
        });

        // 6. Complete turn.
        steps.push(LazyCpStep {
            action: "CompleteTurn",
            state: LazyCpState {
                turn_phase: "completed",
                ..steps.last().expect("prev").state.clone()
            },
        });

        // 7. Rollback turn checkpoint using real `rollback_checkpoint` -> restores exact pre-mutation worktree + untracked + index + HEAD!
        let LazyTurnCheckpoint::Created(ref snap_ref) = cp_enum else {
            panic!("checkpoint must exist");
        };
        rt.block_on(rollback_checkpoint(root_str, snap_ref))
            .expect("rollback_checkpoint");
        wt_ver = wt_ids.intern(hash_worktree(&root), 1);
        idx_ver = idx_ids.intern(hash_git_index(&root), 1);
        let head_restored = head_ids.intern(git(&root, &["rev-parse", "HEAD"]), 1);
        assert_eq!(
            wt_ver, pre_wt,
            "worktree digest must match pre-mutation exactly"
        );
        assert_eq!(
            idx_ver, pre_idx,
            "git index digest must match pre-mutation exactly"
        );
        assert_eq!(
            head_restored, init_head,
            "HEAD commit must remain unchanged"
        );
        assert_eq!(
            fs::read_to_string(root.join("user_notes.txt")).expect("restored untracked"),
            "keep-my-untracked-notes\n"
        );
        assert!(!root.join("agent_extra.txt").exists());
        steps.push(LazyCpStep {
            action: "RollbackTurnCheckpoint",
            state: LazyCpState {
                head_commit: head_restored,
                index_ver: idx_ver,
                worktree_ver: wt_ver,
                turn_phase: "rolled_back",
                ..steps.last().expect("prev").state.clone()
            },
        });

        write_json_trace(
            &out_dir,
            "lazy_checkpoint_concurrent_edits_and_exact_rollback.json",
            &json!({
                "protocol": "LazyCheckpointVsEdits",
                "scenario": "lazy_checkpoint_concurrent_edits_and_exact_rollback",
                "constants": { "MaxSteps": 6 },
                "steps": steps,
            }),
        );
    }
}
