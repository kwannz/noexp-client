//! 职责：验证 `PiTurnBridgeContext` 对 `allowed_skill_roots` / `denied_skill_dirs` 的只读隔离边界与 `projector` 压缩父链保留。
//! 边界与依赖：仅在 `#[cfg(test)]` 下作为 `app::pi::system_skills` 子模块编译，复用真实 `AppContext`、`PiTurnBridgeContext` 与 `projector`。
//! 核心不变量/约束：`read`/`ls`/`find`/`grep` 仅放行允许技能根内且不在 `denied_skill_dirs` 的只读访问；`write`/`edit`、`..` 穿越禁用技能与越界符号链接在全部权限模式下强制拒绝。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use drivers::pi::PiSessionTarget;
use kernel::pi::{PiBridgeOp, PiProxyTokenGrant};
use kernel::{EventSink, PermissionMode, RunEvent, SystemSkillPrefOp, DEFAULT_MODEL_ID};
use serde_json::json;
use store::SecretBackendMode;
use tokio::sync::watch;

use super::super::bridge::PiTurnBridgeContext;
use super::super::config::{build_launch_spec, LaunchSpecParams, PiRuntimePaths, PI_PROVIDER_ID};
use super::super::projector::{
    finalize_turn_projection, insert_turn_placeholders, TurnFinalizeInput,
};
use super::super::sequencer::PiRunSequencer;
use super::SystemSkillRegistry;
use crate::wiring::AppContext;

fn build_test_bridge_ctx(
    ctx: &AppContext,
    conv_id: &str,
    run_id: &str,
    ws: &Path,
    mode: PermissionMode,
) -> (watch::Sender<bool>, PiTurnBridgeContext) {
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let seq = PiRunSequencer::with_usage_tracker(
        run_id.into(),
        None,
        conv_id.into(),
        format!("asst-{run_id}"),
        None,
        Arc::clone(&ctx.store),
        None,
        sink,
    );
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let bctx = PiTurnBridgeContext::new(
        Arc::clone(&ctx.store),
        ctx.pi.model_client_arc(),
        Arc::clone(&ctx.pi.inner.browser),
        None,
        Arc::clone(&ctx.pi.inner.computer_control),
        Arc::clone(&ctx.pi.inner.approvals),
        None,
        Arc::clone(ctx.pi.memory_store()),
        None,
        None,
        seq,
        PiProxyTokenGrant {
            token: "tok".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            run_id: run_id.into(),
        },
        conv_id.into(),
        ws.to_path_buf(),
        true,
        Some(mode),
        None,
        false,
        cancel_rx,
    );
    (cancel_tx, bctx)
}

#[test]
fn single_disabled_skill_does_not_duplicate_pstack_sandbox_read_only_rules() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf();
    let reg = SystemSkillRegistry::with_roots(&tmp.path().join("pi"), vec![repo_root]);
    reg.apply_pref_op(SystemSkillPrefOp::SetSkillEnabled {
        id: "architect".into(),
        enabled: false,
    })
    .expect("disable architect");
    let launch = reg.resolve_for_root_turn().expect("resolve launch");
    assert_eq!(launch.pi_skill_args.len(), 59);
    assert_eq!(launch.denied_skill_dirs.len(), 1);
    assert!(launch.denied_skill_dirs[0].ends_with("architect"));

    let paths = PiRuntimePaths::from_data_dir(&tmp.path().join("data"));
    paths.ensure_dirs().expect("ensure dirs");
    let spec = build_launch_spec(LaunchSpecParams {
        paths: &paths,
        agent_dir_override: None,
        cwd: paths.scratch_workspace_dir.clone(),
        workspace_root: None,
        session: PiSessionTarget::Ephemeral,
        mode: PermissionMode::Yolo,
        provider: PI_PROVIDER_ID,
        model_id: DEFAULT_MODEL_ID,
        thinking_level: "off",
        tools: Vec::new(),
        exclude_tools: Vec::new(),
        system_prompt: None,
        append_system_prompts: Vec::new(),
        skills: launch.pi_skill_args,
        extra_read_only_paths: launch.read_only_root.into_iter().collect(),
        enable_builtin_mcp: false,
        proxy_port: Some(18080),
        proxy_uds_path: None,
    })
    .expect("build_launch_spec");
    let pstack_ro_count = spec
        .sandbox
        .read_only_paths
        .iter()
        .filter(|p| p.to_string_lossy().contains("pstack"))
        .count();
    assert_eq!(
        pstack_ro_count, 1,
        "pack root must cover all 59 skill dirs without redundant read_only_paths"
    );
}

#[test]
fn bridge_allows_enabled_system_skills_and_blocks_disabled_writes_and_escapes() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("data");
        let ws = tmp.path().join("workspace");
        let pack_root = tmp.path().join("pstack");
        let skill_dir = pack_root.join("skills/poteto-mode");
        let skill_md = skill_dir.join("SKILL.md");
        let disabled_dir = pack_root.join("skills/architect");
        let disabled_md = disabled_dir.join("SKILL.md");
        let outside_secret = tmp.path().join("outside_secret.txt");

        fs::create_dir_all(&ws).expect("workspace");
        fs::create_dir_all(&skill_dir).expect("skill_dir");
        fs::create_dir_all(&disabled_dir).expect("disabled_dir");
        fs::write(&skill_md, "---\nname: poteto-mode\n---\n# Body\n").expect("write skill");
        fs::write(&disabled_md, "---\nname: architect\n---\n# Disabled\n").expect("write disabled");
        fs::write(&outside_secret, "top-secret").expect("write outside secret");

        #[cfg(unix)]
        let escape_symlink = {
            let link = skill_dir.join("escape.md");
            std::os::unix::fs::symlink(&outside_secret, &link).expect("create symlink");
            link
        };

        let ctx = AppContext::open_with_secret_mode(
            &data_dir.join("system_skills.db"),
            SecretBackendMode::File,
        )
        .expect("open AppContext");
        let conv = ctx
            .create_conversation(Some("sys-skill-bridge".into()), None, None)
            .expect("create conversation");
        let canon_pack = fs::canonicalize(&pack_root).expect("canonical pack");
        let canon_skill_md = fs::canonicalize(&skill_md).expect("canonical skill md");
        let canon_skill_dir = fs::canonicalize(&skill_dir).expect("canonical skill dir");
        let canon_disabled_dir = fs::canonicalize(&disabled_dir).expect("canonical disabled dir");
        let canon_disabled_md = fs::canonicalize(&disabled_md).expect("canonical disabled md");

        for mode in [
            PermissionMode::Plan,
            PermissionMode::Collaborate,
            PermissionMode::Yolo,
        ] {
            let (cancel_tx, mut bctx) =
                build_test_bridge_ctx(&ctx, &conv.id, "run-sys-skill", &ws, mode);
            bctx.allowed_skill_roots.push(canon_pack.clone());
            bctx.denied_skill_dirs.push(canon_disabled_dir.clone());

            for (tool, path) in [
                ("read", canon_skill_md.as_path()),
                ("ls", canon_skill_dir.as_path()),
                ("find", canon_pack.as_path()),
                ("grep", canon_skill_dir.as_path()),
            ] {
                let dec = bctx
                    .evaluate_before_tool_call(
                        PiBridgeOp::BeforeToolCall,
                        &json!({ "toolName": tool, "input": { "path": path.to_string_lossy() } }),
                    )
                    .await;
                assert!(
                    dec.allow,
                    "{tool} inside enabled system skill root must be allowed in {mode:?}: {:?}",
                    dec.reason
                );
            }

            let via_sibling_dotdot = canon_skill_dir.join("../architect/SKILL.md");
            for (tool, path) in [
                ("read", canon_disabled_md.as_path()),
                ("read", via_sibling_dotdot.as_path()),
                ("ls", canon_disabled_dir.as_path()),
                ("find", canon_disabled_dir.as_path()),
                ("grep", canon_disabled_dir.as_path()),
            ] {
                let dec = bctx
                    .evaluate_before_tool_call(
                        PiBridgeOp::BeforeToolCall,
                        &json!({ "toolName": tool, "input": { "path": path.to_string_lossy() } }),
                    )
                    .await;
                assert!(
                    !dec.allow,
                    "{tool} targeting disabled skill {} must be denied in {mode:?}",
                    path.display()
                );
            }

            let dotdot = canon_skill_dir.join("../../..").join("outside_secret.txt");
            for tool in ["read", "ls", "find", "grep"] {
                let dec = bctx
                    .evaluate_before_tool_call(
                        PiBridgeOp::BeforeToolCall,
                        &json!({ "toolName": tool, "input": { "path": dotdot.to_string_lossy() } }),
                    )
                    .await;
                assert!(
                    !dec.allow,
                    "{tool} with .. traversal out of pack root must be denied in {mode:?}"
                );
            }

            #[cfg(unix)]
            {
                let dec = bctx
                    .evaluate_before_tool_call(
                        PiBridgeOp::BeforeToolCall,
                        &json!({ "toolName": "read", "input": { "path": escape_symlink.to_string_lossy() } }),
                    )
                    .await;
                assert!(
                    !dec.allow,
                    "symlink escaping pack root must be denied in {mode:?}"
                );
            }

            if mode == PermissionMode::Collaborate {
                cancel_tx.send_replace(true);
            }
            for (tool, input) in [
                (
                    "write",
                    json!({ "path": canon_skill_md.to_string_lossy(), "content": "mutated" }),
                ),
                (
                    "edit",
                    json!({ "path": canon_skill_md.to_string_lossy(), "oldText": "Body", "newText": "Hacked" }),
                ),
            ] {
                let dec = bctx
                    .evaluate_before_tool_call(
                        PiBridgeOp::BeforeToolCall,
                        &json!({ "toolName": tool, "input": input }),
                    )
                    .await;
                assert!(
                    !dec.allow,
                    "{tool} inside system skill pack must NEVER be allowed in {mode:?}"
                );
            }
        }
    });
}

#[test]
fn portable_skill_root_allows_read_tools_and_dir_skill_arg_stays_scoped() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("data");
        let ws = tmp.path().join("workspace");
        let container = tmp.path().join("portable_container");
        let skill_dir = container.join("my-skill");
        let refs_dir = skill_dir.join("references");
        let guide_md = refs_dir.join("guide.md");
        let outside = tmp.path().join("outside_secret.txt");

        fs::create_dir_all(&ws).expect("ws");
        fs::create_dir_all(&refs_dir).expect("refs_dir");
        fs::write(&guide_md, "# Reference guide\n").expect("guide");
        fs::write(&outside, "secret").expect("outside");

        let paths = PiRuntimePaths::from_data_dir(&data_dir);
        paths.ensure_dirs().expect("ensure dirs");
        let spec = build_launch_spec(LaunchSpecParams {
            paths: &paths,
            agent_dir_override: None,
            cwd: ws.clone(),
            workspace_root: Some(ws.clone()),
            session: PiSessionTarget::Ephemeral,
            mode: PermissionMode::Plan,
            provider: PI_PROVIDER_ID,
            model_id: DEFAULT_MODEL_ID,
            thinking_level: "off",
            tools: Vec::new(),
            exclude_tools: Vec::new(),
            system_prompt: None,
            append_system_prompts: Vec::new(),
            skills: vec![skill_dir.clone()],
            extra_read_only_paths: Vec::new(),
            enable_builtin_mcp: false,
            proxy_port: Some(18081),
            proxy_uds_path: None,
        })
        .expect("build_launch_spec");
        assert!(spec.sandbox.read_only_paths.contains(&skill_dir));
        assert!(
            !spec.sandbox.read_only_paths.contains(&container),
            "passing a skill directory must never grant its parent container read-only access"
        );

        let ctx = AppContext::open_with_secret_mode(
            &data_dir.join("portable_bridge.db"),
            SecretBackendMode::File,
        )
        .expect("open AppContext");
        let conv = ctx
            .create_conversation(Some("portable-bridge".into()), None, None)
            .expect("create conv");
        let canon_skill = fs::canonicalize(&skill_dir).expect("canon skill");
        let canon_guide = fs::canonicalize(&guide_md).expect("canon guide");
        let canon_refs = fs::canonicalize(&refs_dir).expect("canon refs");

        for mode in [
            PermissionMode::Plan,
            PermissionMode::Collaborate,
            PermissionMode::Yolo,
        ] {
            let (cancel_tx, mut bctx) =
                build_test_bridge_ctx(&ctx, &conv.id, "run-portable", &ws, mode);
            bctx.allowed_skill_roots.push(canon_skill.clone());

            for (tool, target) in [
                ("read", canon_guide.as_path()),
                ("ls", canon_refs.as_path()),
                ("find", canon_skill.as_path()),
                ("grep", canon_refs.as_path()),
            ] {
                let dec = bctx
                    .evaluate_before_tool_call(
                        PiBridgeOp::BeforeToolCall,
                        &json!({ "toolName": tool, "input": { "path": target.to_string_lossy() } }),
                    )
                    .await;
                assert!(
                    dec.allow,
                    "{tool} inside portable allowed_skill_roots must be allowed in {mode:?}: {:?}",
                    dec.reason
                );
            }

            if mode == PermissionMode::Collaborate {
                cancel_tx.send_replace(true);
            }
            let write_dec = bctx
                .evaluate_before_tool_call(
                    PiBridgeOp::BeforeToolCall,
                    &json!({ "toolName": "write", "input": { "path": canon_guide.to_string_lossy(), "content": "x" } }),
                )
                .await;
            assert!(!write_dec.allow, "write inside portable skill root must be denied");
        }
    });
}

#[test]
fn projector_restores_expanded_user_content_without_bypassing_compaction_parent() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let data_dir = tmp.path().join("data");
    let ctx = AppContext::open_with_secret_mode(
        &data_dir.join("projector_compaction.db"),
        SecretBackendMode::File,
    )
    .expect("open AppContext");
    let conv = ctx
        .create_conversation(Some("compaction-parent".into()), None, None)
        .expect("create conv");
    let paths = PiRuntimePaths::from_data_dir(&data_dir);
    paths.ensure_dirs().expect("ensure dirs");
    let session_id = format!("sess-{}", conv.id);
    let jsonl_path: PathBuf = paths.conversation_session_path(&conv.id);

    let head = [
        json!({
            "type": "session",
            "version": 3,
            "id": session_id,
            "timestamp": "2026-01-01T00:00:00Z",
            "cwd": tmp.path().to_string_lossy(),
        }),
        json!({
            "type": "message",
            "id": "u1",
            "parentId": null,
            "timestamp": "2026-01-01T00:00:01Z",
            "message": { "role": "user", "content": [{ "type": "text", "text": "hi" }], "timestamp": 1 }
        }),
        json!({
            "type": "message",
            "id": "a1",
            "parentId": "u1",
            "timestamp": "2026-01-01T00:00:02Z",
            "message": { "role": "assistant", "content": [{ "type": "text", "text": "hello" }], "stopReason": "stop", "timestamp": 2 }
        }),
        json!({
            "type": "compaction",
            "id": "cmp-1",
            "parentId": "a1",
            "timestamp": "2026-01-01T00:00:03Z",
            "summary": "Earlier greeting summary",
            "firstKeptEntryId": "a1",
            "tokensBefore": 120,
        }),
    ]
    .iter()
    .map(|v| serde_json::to_string(v).unwrap())
    .collect::<Vec<_>>()
    .join("\n")
        + "\n";
    fs::write(&jsonl_path, &head).expect("write head jsonl");
    let offset_before_turn = head.len() as u64;
    ctx.store
        .project_pi_session_incremental(&conv.id, &session_id, &jsonl_path)
        .expect("project head");

    insert_turn_placeholders(
        &ctx.store,
        &conv.id,
        Some("a1".into()),
        "u2",
        "a2",
        "/skill:poteto-mode Design a cache",
        Vec::new(),
        DEFAULT_MODEL_ID,
        None,
    )
    .expect("insert turn2 placeholders");

    let tail = [
        json!({
            "type": "message",
            "id": "pi-u2",
            "parentId": "cmp-1",
            "timestamp": "2026-01-01T00:00:04Z",
            "message": {
                "role": "user",
                "content": [{ "type": "text", "text": "/skill:poteto-mode Design a cache\n\n<preloaded_skills>\n- tdd: /pstack/skills/tdd/SKILL.md\n</preloaded_skills>" }],
                "timestamp": 4
            }
        }),
        json!({
            "type": "message",
            "id": "pi-a2",
            "parentId": "pi-u2",
            "timestamp": "2026-01-01T00:00:05Z",
            "message": {
                "role": "assistant",
                "content": [{ "type": "text", "text": "Cache designed." }],
                "stopReason": "stop",
                "timestamp": 5
            }
        }),
    ]
    .iter()
    .map(|v| serde_json::to_string(v).unwrap())
    .collect::<Vec<_>>()
    .join("\n")
        + "\n";
    fs::write(&jsonl_path, format!("{head}{tail}")).expect("append turn2 tail");

    finalize_turn_projection(TurnFinalizeInput {
        store: &ctx.store,
        paths: &paths,
        conv_id: &conv.id,
        session_id: &session_id,
        run_id: "run-compact-parent",
        jsonl_path: &jsonl_path,
        isolated_branch_file: false,
        sync_canonical_jsonl: false,
        has_confirmed_steers: false,
        offset_before_turn,
        user_message_id: "u2",
        user_content: "/skill:poteto-mode Design a cache",
        user_attachments: &[],
        assistant_message_id: "a2",
        model_id: DEFAULT_MODEL_ID,
        bot_id: None,
        streamed_content: "Cache designed.",
        streamed_reasoning: "",
        token_usage: None,
        reasoning_duration_ms: None,
        failed_or_cancelled: false,
        is_retry_existing_user: false,
    })
    .expect("finalize_turn_projection");

    let saved_u2 = ctx.store.get_message_node("u2").expect("get u2");
    assert_eq!(saved_u2.content, "/skill:poteto-mode Design a cache");
    assert_eq!(saved_u2.parent_id.as_deref(), Some("a1"));

    let entries = ctx
        .store
        .list_pi_entries(&session_id)
        .expect("list pi_entries");
    let u2_entry = entries
        .iter()
        .find(|e| e.entry_id == "u2")
        .expect("u2 entry in pi_entries");
    assert_eq!(
        u2_entry.parent_entry_id.as_deref(),
        Some("cmp-1"),
        "restoring expanded user content must preserve non-message compaction parent_entry_id"
    );
}
