//! Card 6 integration tests: M5 3 modes + U8 Fixed baseline Ask + YOLO preconditions,
//! R9 unified SKILL.md + load_skill, M6 @ role direct_delegations, and R14d async title refinement.

use std::path::Path;
use std::process::Command as StdCommand;

use app::wiring::AppContext;
use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{GlobalConfig, PermissionMode, RuleLayer};
use tempfile::tempdir;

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
    // 1. Legacy mode serde compatibility -> 3 canonical modes
    let collab_sup: PermissionMode =
        serde_json::from_str("\"supervised\"").expect("supervised alias");
    let collab_ae: PermissionMode =
        serde_json::from_str("\"auto_edit\"").expect("auto_edit alias");
    let yolo_auto: PermissionMode = serde_json::from_str("\"auto\"").expect("auto alias");
    assert_eq!(collab_sup, PermissionMode::Collaborate);
    assert_eq!(collab_ae, PermissionMode::Collaborate);
    assert_eq!(yolo_auto, PermissionMode::Yolo);
    assert_eq!(PermissionMode::default(), PermissionMode::Collaborate);

    // 2. U8 Fixed baseline: Plan = Deny, Collaborate = Ask, YOLO = Ask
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

    // 3. YOLO 4 preconditions enforced on set_conversation_permission
    let ctx = AppContext::open_in_memory().expect("open_in_memory");
    let conv = ctx
        .create_conversation(Some("YOLO Preconditions".to_string()), None, None)
        .expect("create conv");

    // 3a. Missing workspace bound
    let err_unbound = ctx
        .set_conversation_permission(&conv.id, PermissionMode::Yolo)
        .await
        .expect_err("YOLO must refuse unbound workspace");
    assert_eq!(err_unbound.code(), "PRM-020");
    assert!(err_unbound.to_string().to_ascii_lowercase().contains("workspace"));

    // 3b. Bound non-git dir
    let non_git = tmp.path().join("plain_dir");
    std::fs::create_dir_all(&non_git).expect("plain_dir");
    ctx.bind_workspace(&conv.id, Some(non_git.to_str().expect("utf8")))
        .expect("bind non-git");
    let err_nongit = ctx
        .set_conversation_permission(&conv.id, PermissionMode::Yolo)
        .await
        .expect_err("YOLO must refuse non-git workspace");
    assert_eq!(err_nongit.code(), "PRM-020");
    assert!(err_nongit.to_string().to_ascii_lowercase().contains("git"));
    assert!(err_nongit.to_string().to_ascii_lowercase().contains("worktree"));

    // 3c. Bound git repo without dedicated worktree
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
    assert!(err_no_wt.to_string().to_ascii_lowercase().contains("worktree"));

    // 3d. Dedicated worktree created -> YOLO succeeds and creates checkpoint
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
fn card6_2_unified_skill_md_loader_prompt_index_and_load_skill() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        use core::prompt::compiler::{compile_prompt_with_skills, PromptCompileInput};
        use core::prompt::skill_loader::{
            execute_load_skill, format_skill_index_for_prompt, load_unified_skills, LoadSkillArgs,
            LoadSkillContext, SkillSource,
        };
        use kernel::{AskDecision, EventSink, RunEvent};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let tmp = tempdir().expect("tmp");
        let data_dir = tmp.path().join("data");
        let ws_dir = tmp.path().join("workspace");
        let user_skill_dir = data_dir.join("skills").join("deploy-helper");
        let ws_override_dir = ws_dir.join(".noexp").join("skills").join("deploy-helper");
        std::fs::create_dir_all(&user_skill_dir).expect("mkdir user skill");
        std::fs::create_dir_all(&ws_override_dir).expect("mkdir ws skill");

        std::fs::write(
            user_skill_dir.join("SKILL.md"),
            "---\nname: deploy-helper\ndescription: User deploy checklist\n---\nUSER_SECRET_BODY_DO_NOT_INLINE_12345\n",
        )
        .expect("write user skill");
        std::fs::write(
            ws_override_dir.join("SKILL.md"),
            "---\nname: deploy-helper\ndescription: Workspace deploy checklist\n---\nWORKSPACE_SECRET_BODY_V1_67890\n",
        )
        .expect("write ws skill");

        // 1. Unified loader loads bundled role cards + user + workspace (workspace overrides user)
        let loaded = load_unified_skills(Some(&data_dir), Some(&ws_dir));
        assert!(loaded.iter().any(|s| s.name == "researcher" && s.source == SkillSource::Bundled));
        assert!(loaded.iter().any(|s| s.name == "software_engineer" && s.source == SkillSource::Bundled));
        let deploy = loaded
            .iter()
            .find(|s| s.name == "deploy-helper")
            .expect("deploy-helper loaded");
        assert_eq!(deploy.source, SkillSource::Workspace);
        assert_eq!(deploy.description, "Workspace deploy checklist");

        // 2. Prompt compilation injects ONLY name + description, NEVER full body
        let summaries: Vec<_> = loaded.iter().map(|s| s.summary()).collect();
        let idx_block = format_skill_index_for_prompt(&summaries).expect("index block");
        assert!(idx_block.contains("deploy-helper"));
        assert!(idx_block.contains("Workspace deploy checklist"));
        assert!(!idx_block.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert!(!idx_block.contains("USER_SECRET_BODY_DO_NOT_INLINE_12345"));

        let cfg = GlobalConfig::default();
        let compiled = compile_prompt_with_skills(
            &PromptCompileInput {
                config: &cfg,
                preset: None,
                rolling_summary: None,
                active_path: &[],
                segments: &[],
                rag_docs: &[],
                stored_outputs_count: 0,
                context_window: 128_000,
                calibration_factor: 1.0,
                window_is_estimated: false,
                enable_thinking: false,
                enable_browser: false,
                mode: PermissionMode::Collaborate,
                runtime_info: "model=gpt-4.1",
                project_context: None,
                active_plan: None,
            },
            &summaries,
            &[],
        );
        assert!(compiled.system_prompt.contains("deploy-helper"));
        assert!(compiled.system_prompt.contains("Workspace deploy checklist"));
        assert!(!compiled.system_prompt.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert!(!compiled.system_prompt.contains("USER_SECRET_BODY_DO_NOT_INLINE_12345"));

        // 3. load_skill on workspace skill triggers AskGate once, caches SHA-256, and re-asks if modified
        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let conv = ctx
            .create_conversation(Some("R9 Skill Trust".to_string()), None, None)
            .expect("conv");
        let ask_count = Arc::new(AtomicUsize::new(0));
        let ask_count_c = Arc::clone(&ask_count);
        let gate_c = Arc::clone(&ctx.approval_gate);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                ask_count_c.fetch_add(1, Ordering::SeqCst);
                let _ = gate_c.resolve_with_decision(&req.request_id, AskDecision::ApproveOnce);
            }
        });
        let (_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let tool_ctx = LoadSkillContext {
            data_dir: Some(data_dir.as_path()),
            workspace_root: Some(ws_dir.as_path()),
            conversation_id: &conv.id,
            run_id: "run-r9-1",
            store: ctx.store.as_ref(),
            ask_gate: ctx.approval_gate.as_ref(),
            sink: Arc::clone(&sink),
            cancel_rx: cancel_rx.clone(),
        };

        // First load asks once
        let first = execute_load_skill(
            &tool_ctx,
            LoadSkillArgs {
                name: "deploy-helper".to_string(),
            },
        )
        .await
        .expect("first load_skill");
        assert!(first.body.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert_eq!(ask_count.load(Ordering::SeqCst), 1);

        // Second load with same SHA-256 does NOT ask again
        let second = execute_load_skill(
            &tool_ctx,
            LoadSkillArgs {
                name: "deploy-helper".to_string(),
            },
        )
        .await
        .expect("second load_skill");
        assert!(second.body.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert_eq!(ask_count.load(Ordering::SeqCst), 1);

        // Modify SKILL.md -> SHA-256 changes -> MUST ask again!
        std::fs::write(
            ws_override_dir.join("SKILL.md"),
            "---\nname: deploy-helper\ndescription: Workspace deploy checklist\n---\nWORKSPACE_SECRET_BODY_V2_MODIFIED\n",
        )
        .expect("modify ws skill");
        let third = execute_load_skill(
            &tool_ctx,
            LoadSkillArgs {
                name: "deploy-helper".to_string(),
            },
        )
        .await
        .expect("third load_skill after edit");
        assert!(third.body.contains("WORKSPACE_SECRET_BODY_V2_MODIFIED"));
        assert_eq!(ask_count.load(Ordering::SeqCst), 2);
    });
}
