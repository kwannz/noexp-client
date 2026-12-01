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
