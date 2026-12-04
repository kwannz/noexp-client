//! 职责：固化 `crates/app/src/pi` 投影与回合执行关键修复的属性测试（`proptest`）。
//! 边界与依赖：仅在 `#[cfg(test)]` 下编译，依赖 `super::{config, projector, turn_exec}`、内存 `SqliteStore` 与 `proptest`。
//! 核心不变量/约束：（1）`∀` HTTP 200 JSON 错误体绝不触发首包前自动重发（`B7-01`），仅真实瞬态 HTTP 状态码或连接失败可重试；（2）`∀` 多分支切换序列，`prepare_conversation_pi_session` 始终将 JSONL 尾部锚定在当前选中分支叶节点且不串入非活跃分支压缩段。

use kernel::{CompactionLevel, CompactionSegment, MessageRole, Store};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use store::SqliteStore;

use super::config::PiRuntimePaths;
use super::projector::{nearest_entry_message_id, prepare_conversation_pi_session};
use super::turn_exec::is_pre_delta_retryable;

#[test]
fn http_200_body_errors_never_retry_while_transient_http_statuses_do() {
    let mut runner = TestRunner::new(Config::with_cases(96));
    runner
        .run(
            &("[A-Za-z0-9 _.-]{1,80}", 400_u16..=599_u16),
            |(msg, status)| {
                if msg.starts_with("Gateway request failed:") || msg.contains(" returned HTTP ") {
                    return Ok(());
                }
                assert!(
                    !is_pre_delta_retryable("NET-002", &msg),
                    "B7-01: HTTP 200 JSON error body must never be retried: {msg}"
                );
                let http_detail = format!("Gateway returned HTTP {status}: {msg}");
                let expected = matches!(status, 408 | 429 | 500 | 502 | 503 | 504);
                assert_eq!(is_pre_delta_retryable("NET-002", &http_detail), expected);
                assert!(is_pre_delta_retryable("NET-060", &msg));
                for non_retry_num in [50_u16, 55, 58, 59, 61, 62] {
                    let nr_code = format!("NET-{non_retry_num:03}");
                    assert!(
                        !is_pre_delta_retryable(&nr_code, &http_detail),
                        "UserFixable refusal {nr_code} must never retry even on HTTP {status}"
                    );
                }
                Ok(())
            },
        )
        .expect("proptest B7-01 retry classification");
}

#[test]
fn prepare_conversation_pi_session_reanchors_jsonl_tail_across_branch_switches_and_compactions() {
    let mut runner = TestRunner::new(Config::with_cases(32));
    runner
        .run(
            &(
                2_usize..=5_usize,
                prop::collection::vec(0_usize..10_usize, 1..=6),
            ),
            |(branch_count, switches)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let paths = PiRuntimePaths::from_data_dir(tmp.path());
                let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
                let st: &dyn Store = &store;
                let conv = store
                    .create_conversation(Some("branched".into()), None, None)
                    .expect("conv");
                let u1 = st
                    .add_message_branch(
                        &conv.id,
                        None,
                        MessageRole::User,
                        None,
                        "root".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("u1");
                let mut leaves = Vec::with_capacity(branch_count);
                for idx in 0..branch_count {
                    let a = st
                        .add_message_branch(
                            &conv.id,
                            Some(u1.id.clone()),
                            MessageRole::Assistant,
                            Some("gpt-6.1-terra".into()),
                            format!("branch-reply-{idx}"),
                            None,
                            Vec::new(),
                            None,
                        )
                        .expect("branch");
                    leaves.push(a.id);
                }
                // Attach an active compaction segment exclusively on branch 0.
                st.save_compaction_segment(&CompactionSegment {
                    id: "comp-b0".into(),
                    conversation_id: conv.id.clone(),
                    level: CompactionLevel::Summary,
                    start_message_id: u1.id.clone(),
                    end_message_id: leaves[0].clone(),
                    message_count: 2,
                    original_tokens: 80,
                    compacted_tokens: 16,
                    saved_tokens: 64,
                    summary_text: "B0 summary".into(),
                    restored: false,
                    created_at: "2026-12-01T00:00:00Z".into(),
                })
                .expect("save compaction");

                let init = prepare_conversation_pi_session(
                    &store,
                    &paths,
                    &conv.id,
                    leaves.last().map(String::as_str),
                )
                .expect("init");
                assert!(init.reloaded_from_sqlite);

                for pick in switches {
                    let b_idx = pick % branch_count;
                    let target = &leaves[b_idx];
                    store
                        .switch_branch(&conv.id, &u1.id, target)
                        .expect("switch");
                    let prep =
                        prepare_conversation_pi_session(&store, &paths, &conv.id, Some(target))
                            .expect("prep");
                    let entries = store.list_pi_entries(&prep.session_id).expect("entries");
                    let cur = store
                        .get_projection_cursor(&prep.session_id)
                        .expect("cursor")
                        .expect("cursor exists");
                    let tail = nearest_entry_message_id(&entries, cur.last_entry_id.as_deref());
                    assert_eq!(tail.as_deref(), Some(target.as_str()));

                    // When b_idx != 0, the JSONL leaf ancestor chain must NOT walk through comp-b0!
                    if b_idx != 0 {
                        let mut walk = cur.last_entry_id;
                        while let Some(eid) = walk {
                            assert_ne!(
                                eid, "comp-b0",
                                "inactive branch compaction leaked into active chain"
                            );
                            walk = entries
                                .iter()
                                .find(|e| e.entry_id == eid)
                                .and_then(|e| e.parent_entry_id.clone());
                        }
                    }
                }
                Ok(())
            },
        )
        .expect("proptest branch switching & compaction isolation");
}
