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

#[test]
fn mcp_and_pi_read_only_paths_never_reallow_sensitive_host_or_appdata_paths() {
    use drivers::pi::{is_allowed_pi_read_only_path, PiSandboxPolicy};
    use kernel::PluginManifest;

    use super::config::is_allowed_mcp_host_file_path;
    use super::mcp::validate_mcp_manifest_paths;

    let mut runner = TestRunner::new(Config::with_cases(48));
    runner
        .run(
            &("[a-z0-9_-]{1,16}", 0_usize..=10_usize),
            |(leaf_stem, pick)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let fake_home = tmp.path().join("home");
                let data_dir = tmp.path().join("appdata");
                let ws_dir = tmp.path().join("ws");
                let ext_plugin_dir = tmp.path().join("external_plugin");
                std::fs::create_dir_all(&fake_home).expect("home");
                std::fs::create_dir_all(data_dir.join("pi").join("sessions")).expect("sessions");
                std::fs::create_dir_all(data_dir.join("pi").join("skills").join("demo"))
                    .expect("skills");
                std::fs::create_dir_all(&ws_dir).expect("ws");
                std::fs::create_dir_all(&ext_plugin_dir).expect("ext_plugin_dir");

                let protected_candidates = [
                    fake_home.join(".ssh").join(format!("id_{leaf_stem}")),
                    fake_home.join(".aws").join(format!("cred_{leaf_stem}")),
                    fake_home.join(".gnupg").join(format!("key_{leaf_stem}")),
                    fake_home
                        .join("Library")
                        .join("Keychains")
                        .join(format!("{leaf_stem}.keychain-db")),
                    fake_home.join(".kube").join(format!("cfg_{leaf_stem}")),
                    fake_home.join(".docker").join(format!("{leaf_stem}.json")),
                    fake_home
                        .join(".config")
                        .join("gcloud")
                        .join(format!("{leaf_stem}.db")),
                    fake_home
                        .join("Library")
                        .join("Application Support")
                        .join("ai.noexp.workspace.gray")
                        .join(format!("{leaf_stem}.db")),
                    data_dir.join(".noexp_secret"),
                    data_dir.join(format!(".noexp_palace_{leaf_stem}.secret")),
                    data_dir
                        .join("pi")
                        .join("sessions")
                        .join(format!("{leaf_stem}.jsonl")),
                ];
                let target = &protected_candidates[pick % protected_candidates.len()];
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).expect("create target parent");
                }
                std::fs::write(target, "SENSITIVE").expect("write target");

                let policy = PiSandboxPolicy {
                    workspace_root: Some(ws_dir.clone()),
                    data_dir: Some(data_dir.clone()),
                    ..PiSandboxPolicy::default()
                };

                assert!(
                    !is_allowed_pi_read_only_path(target, &policy, &fake_home),
                    "sandbox read_only_paths must reject protected path {}",
                    target.display()
                );
                assert!(
                    !is_allowed_pi_read_only_path(&fake_home, &policy, &fake_home),
                    "sandbox read_only_paths must reject $HOME ancestor"
                );
                assert!(
                    !is_allowed_pi_read_only_path(&data_dir, &policy, &fake_home),
                    "sandbox read_only_paths must reject <data_dir> root"
                );
                assert!(
                    !is_allowed_mcp_host_file_path(target, &data_dir, Some(&fake_home)),
                    "MCP host path validator must reject {}",
                    target.display()
                );

                #[cfg(unix)]
                {
                    let link_path = ws_dir.join(format!("link_{leaf_stem}"));
                    std::os::unix::fs::symlink(target, &link_path).expect("symlink");
                    assert!(
                        !is_allowed_pi_read_only_path(&link_path, &policy, &fake_home),
                        "symlink to protected path must be rejected in sandbox read_only_paths"
                    );
                    assert!(
                        !is_allowed_mcp_host_file_path(&link_path, &data_dir, Some(&fake_home)),
                        "symlink to protected path must be rejected in MCP validator"
                    );
                }

                // Managed skill inside `<data_dir>/pi/skills` is allowed for pi's `--skill`, never for MCP.
                let skill_md = data_dir
                    .join("pi")
                    .join("skills")
                    .join("demo")
                    .join("SKILL.md");
                std::fs::write(&skill_md, "# skill\n").expect("write skill");
                assert!(is_allowed_pi_read_only_path(&skill_md, &policy, &fake_home));
                assert!(!is_allowed_mcp_host_file_path(
                    &skill_md,
                    &data_dir,
                    Some(&fake_home)
                ));

                // External plugin entry outside `<data_dir>` and sensitive host dirs IS allowed.
                let ok_entry = ext_plugin_dir.join("server.mjs");
                std::fs::write(&ok_entry, "// ok\n").expect("ok entry");
                assert!(is_allowed_mcp_host_file_path(
                    &ok_entry,
                    &data_dir,
                    Some(&fake_home)
                ));

                // `validate_mcp_manifest_paths` rejects `<data_dir>` targets with PLG-002.
                let data_session = data_dir
                    .join("pi")
                    .join("sessions")
                    .join(format!("{leaf_stem}.jsonl"));
                let bad_manifest = PluginManifest {
                    id: "bad-mcp".into(),
                    name: "Bad".into(),
                    version: "0.1.0".into(),
                    description: String::new(),
                    command: "node".into(),
                    args: vec![data_session.to_string_lossy().into_owned()],
                    entry_path: ok_entry.to_string_lossy().into_owned(),
                    env_allowlist: Vec::new(),
                    manifest_hash: String::new(),
                    entry_hash: String::new(),
                };
                let err = validate_mcp_manifest_paths(&bad_manifest, &data_dir)
                    .expect_err("must reject data_dir arg");
                assert_eq!(err.code(), "PLG-002");
                Ok(())
            },
        )
        .expect("proptest sandbox & MCP path confinement");
}

#[test]
fn conversation_untrusted_tool_history_tracks_active_branch_taint_accurately() {
    use kernel::RunItem;

    use super::bridge::{bridged_tool_names, conversation_has_untrusted_tool_history};

    let mut runner = TestRunner::new(Config::with_cases(48));
    runner
        .run(
            &(
                0_usize..=3_usize,
                prop::bool::ANY,
                prop_oneof![
                    Just("read"),
                    Just("bash"),
                    Just("workspace_read_file"),
                    Just("mcp__demo__echo"),
                ],
                prop::bool::ANY,
            ),
            |(pure_remember_calls, has_untrusted_call, untrusted_tool, switch_away)| {
                let store = SqliteStore::open_in_memory().expect("sqlite");
                let st: &dyn Store = &store;
                let conv = store
                    .create_conversation(Some("taint".into()), None, None)
                    .expect("conv");
                let u1 = st
                    .add_message_branch(
                        &conv.id,
                        None,
                        MessageRole::User,
                        None,
                        "hello".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("u1");
                let a_tainted = st
                    .add_message_branch(
                        &conv.id,
                        Some(u1.id.clone()),
                        MessageRole::Assistant,
                        Some("gpt-6.1-terra".into()),
                        "reply1".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("a_tainted");

                for i in 0..pure_remember_calls {
                    store
                        .append_run_item(
                            &a_tainted.id,
                            "run-1",
                            1,
                            &RunItem::FunctionCall {
                                call_id: format!("rem_{i}"),
                                name: bridged_tool_names().remember.to_string(),
                                arguments: r#"{"content":"pref"}"#.into(),
                            },
                        )
                        .expect("append_run_item remember");
                }
                if has_untrusted_call {
                    store
                        .append_run_item(
                            &a_tainted.id,
                            "run-1",
                            1,
                            &RunItem::FunctionCall {
                                call_id: "untrusted_1".into(),
                                name: untrusted_tool.to_string(),
                                arguments: "{}".into(),
                            },
                        )
                        .expect("append_run_item untrusted");
                }

                assert_eq!(
                    conversation_has_untrusted_tool_history(&store, &conv.id),
                    has_untrusted_call
                );

                if switch_away {
                    let a_clean = st
                        .add_message_branch(
                            &conv.id,
                            Some(u1.id.clone()),
                            MessageRole::Assistant,
                            Some("gpt-6.1-terra".into()),
                            "clean sibling".into(),
                            None,
                            Vec::new(),
                            None,
                        )
                        .expect("a_clean");
                    store
                        .switch_branch(&conv.id, &u1.id, &a_clean.id)
                        .expect("switch");
                    assert!(
                        !conversation_has_untrusted_tool_history(&store, &conv.id),
                        "clean sibling branch must not inherit taint from inactive sibling"
                    );
                }
                Ok(())
            },
        )
        .expect("proptest untrusted taint history");
}

#[test]
fn mcp_server_entry_emits_only_present_non_forbidden_env_vars() {
    use kernel::PluginManifest;

    use super::config::build_single_mcp_server_entry;

    let mut runner = TestRunner::new(Config::with_cases(32));
    runner
        .run(&"[A-Z]{4,10}", |suffix| {
            let unset_key = format!("DEMO_UNSET_OPT_{suffix}");
            std::env::remove_var(&unset_key);
            let forbidden_key = format!("DEMO_SECRET_{suffix}");

            // `PATH` is guaranteed set in test environments and permitted by `is_forbidden_pi_env_key`.
            let has_path = std::env::var("PATH").is_ok();
            let manifest = PluginManifest {
                id: "env-probe".into(),
                name: "Env Probe".into(),
                version: "0.1.0".into(),
                description: String::new(),
                command: "node".into(),
                args: vec!["server.mjs".into()],
                entry_path: String::new(),
                env_allowlist: vec![unset_key.clone(), forbidden_key.clone(), "PATH".into()],
                manifest_hash: String::new(),
                entry_hash: String::new(),
            };
            let entry = build_single_mcp_server_entry(&manifest);
            let env_obj = entry
                .get("env")
                .and_then(serde_json::Value::as_object)
                .expect("env map");
            assert!(
                !env_obj.contains_key(&unset_key),
                "unset env var '{unset_key}' must not be emitted as dangling ${{...}} placeholder"
            );
            assert!(
                !env_obj.contains_key(&forbidden_key),
                "forbidden secret env var '{forbidden_key}' must never be emitted"
            );
            assert_eq!(env_obj.contains_key("PATH"), has_path);
            if has_path {
                assert_eq!(env_obj["PATH"], "${PATH}");
            }
            Ok(())
        })
        .expect("proptest MCP env_allowlist filtering");
}
