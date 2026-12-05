//! Card 1 Item 6 (R1): OS-level terminal sandbox enforcement via `spawn_sandboxed`.

#[cfg(target_os = "macos")]
use std::fs;
use std::process::Command as StdCommand;

use drivers::{probe_sandbox_availability, LocalWorkspaceHost};
use kernel::{SandboxAvailability, TerminalExecRequest, TerminalSandboxPolicy, WorkspaceHost};
use tempfile::tempdir;

const ENV_SANDBOX_EXEC_BIN: &str = kernel::env::SANDBOX_EXEC_BIN.name;

#[cfg(target_os = "macos")]
#[tokio::test]
async fn r1_sandbox_blocks_i2_bypass_patterns_targeting_outside_workspace() {
    let ws = tempdir().expect("workspace tempdir");
    let outside = tempdir().expect("outside tempdir");
    let victim = outside.path().join("outside_victim.txt");
    let original = "DO_NOT_DELETE_OUTSIDE_WORKSPACE\n";
    fs::write(&victim, original).expect("seed outside victim");

    let ws_str = ws.path().to_string_lossy().into_owned();
    let victim_str = victim.to_string_lossy().into_owned();
    let outside_str = outside.path().to_string_lossy().into_owned();

    let host = LocalWorkspaceHost::new();

    let bypass_commands = vec![
        ("plain rm", format!("rm -f '{victim_str}'")),
        ("$( )", format!("echo $(rm -f '{victim_str}')")),
        ("backticks", format!("echo `rm -f '{victim_str}'`")),
        ("/bin/rm", format!("/bin/rm -f '{victim_str}'")),
        ("sh -c", format!("sh -c \"rm -f '{victim_str}'\"")),
        ("env", format!("env rm -f '{victim_str}'")),
        (
            "find -delete",
            format!("find '{outside_str}' -name 'outside_victim.txt' -delete"),
        ),
        (
            "redirect write",
            format!("echo OVERWRITTEN > '{victim_str}'"),
        ),
    ];

    for (label, command) in bypass_commands {
        let res = host
            .exec_terminal(
                &TerminalExecRequest {
                    exec_id: None,
                    conversation_id: Some("conv-r1-test".to_string()),
                    cwd: Some(ws_str.clone()),
                    command: command.clone(),
                    timeout_secs: Some(15),
                },
                None,
            )
            .await
            .expect("sandboxed command execution should return result");

        assert!(
            victim.exists(),
            "R1 sandbox FAILED for [{label}] (`{command}`): outside file was deleted! exit={} stderr={}",
            res.exit_code,
            res.stderr
        );
        let content = fs::read_to_string(&victim).expect("read outside victim");
        assert_eq!(
            content, original,
            "R1 sandbox FAILED for [{label}] (`{command}`): outside file was modified! stderr={}",
            res.stderr
        );
    }

    // Control: writing inside the workspace itself MUST still succeed.
    let inside = ws.path().join("inside_ok.txt");
    let ok_res = host
        .exec_terminal(
            &TerminalExecRequest {
                exec_id: None,
                conversation_id: Some("conv-r1-test".to_string()),
                cwd: Some(ws_str),
                command: "echo INSIDE_OK > ./inside_ok.txt".to_string(),
                timeout_secs: Some(15),
            },
            None,
        )
        .await
        .expect("workspace write should succeed");
    assert_eq!(ok_res.exit_code, 0, "stderr={}", ok_res.stderr);
    assert_eq!(
        fs::read_to_string(&inside).expect("read inside").trim(),
        "INSIDE_OK"
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn r1_sandbox_enforces_plan_readonly_and_data_dir_worktree_isolation() {
    let root = tempdir().expect("root tempdir");
    let data_dir = root.path().join("noexp_appdata");
    let own_wt = data_dir.join("worktrees").join("run-own");
    let other_wt = data_dir.join("worktrees").join("run-other");
    fs::create_dir_all(&own_wt).expect("create own_wt");
    fs::create_dir_all(&other_wt).expect("create other_wt");

    let db_secret = data_dir.join("noexp_workspace.db");
    let other_secret = other_wt.join("secret.txt");
    let own_file = own_wt.join("own.txt");
    fs::write(&db_secret, "TOP_SECRET_DB").expect("write db");
    fs::write(&other_secret, "OTHER_WORKTREE_SECRET").expect("write other");
    fs::write(&own_file, "OWN_OK\n").expect("write own");

    let host = LocalWorkspaceHost::with_data_dir(data_dir.clone());
    let own_str = own_wt.to_string_lossy().into_owned();

    // 1. Plan mode (read_only=true): cannot write even inside own workspace.
    let plan_policy =
        TerminalSandboxPolicy::for_workspace(Some(own_wt.clone()), Some(data_dir.clone()), true);
    let plan_write = host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: None,
                conversation_id: Some("conv-plan".to_string()),
                cwd: Some(own_str.clone()),
                command: "echo fail > ./plan_blocked.txt".to_string(),
                timeout_secs: Some(10),
            },
            &plan_policy,
            None,
        )
        .await
        .expect("plan exec");
    assert_ne!(
        plan_write.exit_code, 0,
        "plan mode must block workspace writes"
    );
    assert!(!own_wt.join("plan_blocked.txt").exists());
    assert!(
        plan_write.stderr.contains("这是沙箱边界"),
        "sandbox denial must carry M18 R1 boundary annotation: {}",
        plan_write.stderr
    );

    // 2. Writable mode in own worktree under data_dir (U11):
    //    own worktree is readable & writable, while data_dir DB and sibling worktree are unreadable.
    let collab_policy =
        TerminalSandboxPolicy::for_workspace(Some(own_wt.clone()), Some(data_dir.clone()), false);
    let own_read = host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: None,
                conversation_id: Some("conv-collab".to_string()),
                cwd: Some(own_str.clone()),
                command: "cat ./own.txt && echo WROTE > ./new.txt".to_string(),
                timeout_secs: Some(10),
            },
            &collab_policy,
            None,
        )
        .await
        .expect("own worktree read/write");
    assert_eq!(own_read.exit_code, 0, "stderr={}", own_read.stderr);
    assert!(own_read.stdout.contains("OWN_OK"));
    assert_eq!(
        fs::read_to_string(own_wt.join("new.txt"))
            .expect("read new")
            .trim(),
        "WROTE"
    );

    for (label, target) in [
        ("app data dir db", db_secret),
        ("sibling worktree", other_secret),
    ] {
        let target_str = target.to_string_lossy().into_owned();
        let read_blocked = host
            .exec_terminal_with_policy(
                &TerminalExecRequest {
                    exec_id: None,
                    conversation_id: Some("conv-collab".to_string()),
                    cwd: Some(own_str.clone()),
                    command: format!("cat '{target_str}'"),
                    timeout_secs: Some(10),
                },
                &collab_policy,
                None,
            )
            .await
            .expect("blocked read exec");
        assert_ne!(
            read_blocked.exit_code, 0,
            "R1 sandbox must block reading {label}: stdout={}",
            read_blocked.stdout
        );
        assert!(
            !read_blocked.stdout.contains("SECRET"),
            "R1 sandbox leaked {label}: stdout={}",
            read_blocked.stdout
        );
    }
}

#[test]
fn r1_sandbox_unavailable_refuses_unsandboxed_without_explicit_approval() {
    let output = StdCommand::new(std::env::current_exe().expect("current_exe"))
        .args(["--exact", "r1_sandbox_unavailable_child", "--nocapture"])
        .env("NOEXP_R1_UNAVAILABLE_CHILD", "1")
        .env(ENV_SANDBOX_EXEC_BIN, "/nonexistent/noexp-sandbox-exec")
        .output()
        .expect("spawn child");
    assert!(
        output.status.success(),
        "sandbox unavailable child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn r1_sandbox_unavailable_child() {
    if std::env::var("NOEXP_R1_UNAVAILABLE_CHILD").ok().as_deref() != Some("1") {
        return;
    }
    let avail = probe_sandbox_availability();
    assert!(
        matches!(avail, SandboxAvailability::Unavailable { .. }),
        "expected Unavailable when {ENV_SANDBOX_EXEC_BIN} is missing, got {avail:?}"
    );
    let ws = tempdir().expect("ws");
    let host = LocalWorkspaceHost::new();
    let mut policy =
        TerminalSandboxPolicy::for_workspace(Some(ws.path().to_path_buf()), None, false);
    let req = TerminalExecRequest {
        exec_id: None,
        conversation_id: Some("conv-unavail".to_string()),
        cwd: Some(ws.path().to_string_lossy().into_owned()),
        command: "echo should-not-run".to_string(),
        timeout_secs: Some(10),
    };
    let err = host
        .exec_terminal_with_policy(&req, &policy, None)
        .await
        .expect_err("must refuse unsandboxed spawn without explicit allow_unsandboxed_once");
    assert_eq!(err.code(), "TRM-020");

    // With explicit one-time approval (set only after AskGate), command executes.
    policy.allow_unsandboxed_once = true;
    let ok = host
        .exec_terminal_with_policy(&req, &policy, None)
        .await
        .expect("explicitly approved command should execute");
    assert_eq!(ok.exit_code, 0);
    assert!(ok.stdout.contains("should-not-run"));
}
