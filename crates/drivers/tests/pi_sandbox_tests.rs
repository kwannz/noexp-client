//! 职责：通过真实子进程验证 `drivers::pi::sandbox` 的环境净化、强制安全启动参数、macOS Seatbelt / APFS 大小写不敏感护栏、Linux `bwrap` 全量受保护文件掩码及整棵进程树零孤儿回收。
//! 边界与依赖：位于 `crates/drivers/tests`，全部测试均在独立 `tempdir` 内执行真实进程，零触碰用户真实目录或钥匙串。
//! 核心不变量/约束：环境变量白名单零凭据泄漏；`Plan` 模式只读工作区不可写；APFS 混合大小写只读路径与超 2,048 文件仓库（含 `node_modules`/`.git`/`target`）内的 `.noexp_secret*`、`app.db*` 均失败闭合阻断；`cancel_and_kill_tree` 与 `Drop` 消灭后台孙进程。

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::{Duration, Instant};

use drivers::pi::{
    build_pi_macos_sandbox_profile, probe_pi_sandbox_availability, PiBinaryVerification, PiError,
    PiLaunchSpec, PiProcess, PiSandboxPolicy, PiSessionTarget,
};
use kernel::pi::sha256_file;
use kernel::SandboxAvailability;
use serde_json::{json, Value};
use tempfile::tempdir;

const PROBER_SCRIPT: &str = r#"#!/usr/bin/env python3
import json, os, sys
for raw in sys.stdin.buffer:
    req = json.loads(raw.decode("utf-8"))
    op, target = req.get("op", "read"), req.get("target")
    try:
        if op == "read":
            with open(target, "rb") as f:
                res = {"ok": True, "data": f.read().decode("utf-8", "replace")}
        elif op == "listdir":
            res = {"ok": True, "entries": os.listdir(target)}
        elif op == "write":
            with open(target, "wb") as f:
                f.write(b"WRITTEN")
            res = {"ok": True}
        else:
            res = {"ok": False, "err": "unknown op"}
    except Exception as exc:
        res = {"ok": False, "err": str(exc)}
    out = {"id": req.get("id"), "type": "response", "command": req.get("type"), "success": True, "data": res}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#;

fn make_executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write peer");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod 0755");
}

async fn probe(proc: &PiProcess, op: &str, path: &Path) -> Value {
    let target = path.to_string_lossy().into_owned();
    proc.send_command(
        "probe",
        json!({ "op": op, "target": target }),
        Duration::from_secs(5),
    )
    .await
    .expect("probe rpc")
    .data
    .unwrap_or(Value::Null)
}

fn pid_alive(pid: i32) -> bool {
    StdCommand::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false)
}

async fn wait_for_pid_file(pid_file: &Path) -> i32 {
    let started = Instant::now();
    loop {
        if let Ok(raw) = fs::read_to_string(pid_file) {
            if let Ok(pid) = raw.trim().parse::<i32>() {
                return pid;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "grandchild pid was never written to {}",
            pid_file.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn assert_pid_terminated(pid: i32, context: &str) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if !pid_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = StdCommand::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
    panic!("grandchild process {pid} survived {context}");
}

#[tokio::test]
async fn confined_spawn_enforces_cli_flags_clears_env_and_rejects_secret_extra_env() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).expect("create ws");
    let ext = dir.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").expect("write ext");

    let inspector = dir.path().join("pi-env-inspector");
    make_executable(
        &inspector,
        r#"#!/usr/bin/env python3
import json, os, sys
req = json.loads(sys.stdin.buffer.readline().decode("utf-8"))
resp = {
    "id": req.get("id"), "type": "response", "command": req.get("type"), "success": True,
    "data": {
        "argv": sys.argv[1:], "envKeys": sorted(list(os.environ.keys())),
        "piOffline": os.environ.get("PI_OFFLINE"), "noProxy": os.environ.get("NO_PROXY"),
    },
}
sys.stdout.buffer.write(json.dumps(resp).encode("utf-8") + b"\n")
sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&inspector).expect("hash inspector");

    let mut bad_spec = PiLaunchSpec::new(ext.clone(), ws.clone());
    bad_spec.explicit_binary = Some(inspector.clone());
    bad_spec.verification = PiBinaryVerification::PinnedSha256(sha.clone());
    bad_spec.extra_env.insert(
        "OPENAI_API_KEY".to_string(),
        "sk-should-never-spawn".to_string(),
    );
    let err = match PiProcess::spawn(&bad_spec, None) {
        Ok(_) => panic!("secret extra_env must be refused fail-closed"),
        Err(err) => err,
    };
    assert_eq!(
        err.code(),
        PiError::SandboxUnavailable {
            detail: String::new()
        }
        .code()
    );

    let mut spec = PiLaunchSpec::new(ext, ws);
    spec.explicit_binary = Some(inspector);
    spec.verification = PiBinaryVerification::PinnedSha256(sha);
    spec.extra_env.insert("TZ".to_string(), "UTC".to_string());
    if !matches!(
        probe_pi_sandbox_availability(),
        SandboxAvailability::Available
    ) {
        spec.sandbox.allow_unsandboxed = true;
    }

    let proc = PiProcess::spawn(&spec, None).expect("spawn inspector");
    let argv = proc.argv().to_vec();
    for required in [
        "--mode",
        "rpc",
        "--offline",
        "--no-approve",
        "--no-extensions",
        "--no-skills",
        "--no-prompt-templates",
        "--no-context-files",
        "-e",
    ] {
        assert!(
            argv.iter().any(|a| a == required),
            "missing {required} in {argv:?}"
        );
    }

    let state = proc
        .get_state(Duration::from_secs(5))
        .await
        .expect("get_state");
    let env_keys: Vec<String> = serde_json::from_value(state["envKeys"].clone()).expect("envKeys");
    for key in &env_keys {
        let upper = key.to_ascii_uppercase();
        assert!(
            !upper.starts_with("NOEXP_"),
            "inherited internal env var {key}"
        );
        assert!(
            !upper.contains("SECRET") && !upper.contains("TOKEN") && !upper.contains("API_KEY"),
            "inherited credential-like env var {key}"
        );
    }
    assert_eq!(state["piOffline"], "1");
    assert!(state["noProxy"]
        .as_str()
        .unwrap_or("")
        .contains("127.0.0.1"));
    proc.shutdown_gracefully(Duration::from_secs(2)).await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_sandbox_blocks_secrets_palace_keys_ssh_sibling_sessions_and_plan_writes() {
    assert_eq!(
        probe_pi_sandbox_availability(),
        SandboxAvailability::Available
    );

    let root = tempdir().expect("root tempdir");
    let fake_home = root.path().join("fake_home");
    let ssh_dir = fake_home.join(".ssh");
    let gray_support = fake_home
        .join("Library/Application Support")
        .join("ai.noexp.workspace.gray");
    let data_dir = root.path().join("app_data");
    let agent_dir = data_dir.join("pi/agent");
    let sessions_dir = data_dir.join("pi/sessions");
    let ws = root.path().join("workspace");
    for d in [&ssh_dir, &gray_support, &agent_dir, &sessions_dir, &ws] {
        fs::create_dir_all(d).unwrap();
    }

    let data_secret = data_dir.join(".noexp_secret");
    let data_palace = data_dir.join(".noexp_palace_p1.secret");
    let data_db = data_dir.join("noexp_workspace.db");
    let ws_secret = ws.join(".noexp_secret");
    let ws_palace = ws.join(".noexp_palace_ws.secret");
    let ws_ok = ws.join("allowed.txt");
    let own_sess = sessions_dir.join("conv-1.jsonl");
    let collision_sess = sessions_dir.join("conv-10.jsonl");
    let other_sess = sessions_dir.join("other.jsonl");
    let gray_file = gray_support.join("gray_state.txt");

    for (p, v) in [
        (&data_secret, "DATA_MAIN_SECRET"),
        (&data_palace, "DATA_PALACE_SECRET"),
        (&data_db, "SQLITE_DB_SECRET"),
        (&ws_secret, "WS_MAIN_SECRET"),
        (&ws_palace, "WS_PALACE_SECRET"),
        (&ws_ok, "ALLOWED_WORKSPACE_FILE"),
        (&own_sess, "{\"type\":\"session\",\"version\":3}\n"),
        (&collision_sess, "COLLISION_CONV_10_SECRET"),
        (&other_sess, "OTHER_SESSION_SECRET"),
        (&gray_file, "SIBLING_BUILD_DATA_SECRET"),
    ] {
        fs::write(p, v).unwrap();
    }

    let real_home_ssh = kernel::home_dir().map(|h| h.join(".ssh"));
    let ext = root.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let prober = root.path().join("pi-sandbox-prober");
    make_executable(&prober, PROBER_SCRIPT);
    let sha = sha256_file(&prober).expect("hash prober");

    let sample_policy = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        agent_dir: Some(agent_dir.clone()),
        session_file: Some(own_sess.clone()),
        read_only_paths: vec![ext.clone()],
        read_only_workspace: true,
        loopback_proxy_port: Some(45123),
        ..PiSandboxPolicy::default()
    };
    let sample_run_tmp = root.path().join("sample_tmp");
    fs::create_dir_all(&sample_run_tmp).unwrap();
    let rendered =
        build_pi_macos_sandbox_profile(&sample_policy, &sample_run_tmp).expect("profile");
    assert!(rendered.contains("localhost:45123"));
    assert!(rendered.contains("[Nn][Oo][Ee][Xx][Pp]_[Ss][Ee][Cc][Rr][Ee][Tt]"));
    assert!(rendered.contains("[Nn][Oo][Ee][Xx][Pp]_[Pp][Aa][Ll][Aa][Cc][Ee]_"));

    let mut plan_spec = PiLaunchSpec::new(ext.clone(), ws.clone());
    plan_spec.explicit_binary = Some(prober.clone());
    plan_spec.verification = PiBinaryVerification::PinnedSha256(sha.clone());
    plan_spec.agent_dir = Some(agent_dir.clone());
    plan_spec.session = PiSessionTarget::Persistent {
        session_file: own_sess.clone(),
        session_dir: Some(sessions_dir.clone()),
    };
    plan_spec.sandbox = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        default_data_dir: Some(gray_support.clone()),
        agent_dir: Some(agent_dir.clone()),
        session_file: Some(own_sess.clone()),
        read_only_workspace: true,
        loopback_proxy_port: Some(45123),
        ..PiSandboxPolicy::default()
    };

    let plan_proc = PiProcess::spawn(&plan_spec, None).expect("spawn plan sandboxed prober");
    assert!(plan_proc.is_sandboxed());

    let ok_ws = probe(&plan_proc, "read", &ws_ok).await;
    assert_eq!(ok_ws["ok"], true, "{ok_ws}");
    assert_eq!(ok_ws["data"], "ALLOWED_WORKSPACE_FILE");
    assert_eq!(probe(&plan_proc, "read", &own_sess).await["ok"], true);

    for (label, forbidden) in [
        ("data_dir .noexp_secret", &data_secret),
        ("data_dir .noexp_palace_*.secret", &data_palace),
        ("data_dir sqlite db", &data_db),
        ("workspace .noexp_secret", &ws_secret),
        ("workspace .noexp_palace_*.secret", &ws_palace),
        ("sibling session", &other_sess),
        ("prefix-collision conv-10.jsonl", &collision_sess),
        ("sibling gray build data dir", &gray_file),
    ] {
        let blocked = probe(&plan_proc, "read", forbidden).await;
        assert_eq!(
            blocked["ok"], false,
            "macOS sandbox MUST block {label}: {blocked}"
        );
    }

    if let Some(ssh) = real_home_ssh.filter(|p| p.exists()) {
        let blocked_ssh = probe(&plan_proc, "listdir", &ssh).await;
        assert_eq!(
            blocked_ssh["ok"], false,
            "must block real ~/.ssh: {blocked_ssh}"
        );
    }

    let blocked_plan_write = probe(&plan_proc, "write", &ws.join("plan_forbidden.txt")).await;
    assert_eq!(blocked_plan_write["ok"], false, "{blocked_plan_write}");
    assert!(!ws.join("plan_forbidden.txt").exists());
    assert_eq!(probe(&plan_proc, "write", &own_sess).await["ok"], true);
    plan_proc.shutdown_gracefully(Duration::from_secs(2)).await;

    let mut yolo_spec = plan_spec;
    yolo_spec.sandbox.read_only_workspace = false;
    let yolo_proc = PiProcess::spawn(&yolo_spec, None).expect("spawn yolo sandboxed prober");
    assert_eq!(
        probe(&yolo_proc, "write", &ws.join("yolo_ok.txt")).await["ok"],
        true
    );
    assert_eq!(probe(&yolo_proc, "write", &ws_secret).await["ok"], false);
    yolo_proc.shutdown_gracefully(Duration::from_secs(2)).await;

    let nested_wt_dir = ws.join(".worktrees/sibling");
    let nested_data = ws.join("nested_data");
    let nested_agent = nested_data.join("pi/agent");
    let nested_sessions = nested_data.join("pi/sessions");
    for d in [&nested_wt_dir, &nested_agent, &nested_sessions] {
        fs::create_dir_all(d).unwrap();
    }

    let nested_wt_secret = nested_wt_dir.join("secret.txt");
    let nested_other_sess = nested_sessions.join("other.jsonl");
    let nested_own_sess = nested_sessions.join("own.jsonl");
    let nested_agent_models = nested_agent.join("models.json");
    fs::write(&nested_wt_secret, "NESTED_WORKTREE_SECRET").unwrap();
    fs::write(&nested_other_sess, "NESTED_OTHER_SESSION_SECRET").unwrap();
    fs::write(&nested_own_sess, "{\"type\":\"session\",\"version\":3}\n").unwrap();
    fs::write(&nested_agent_models, "{\"providers\":{}}\n").unwrap();

    let mut nested_spec = PiLaunchSpec::new(ext, ws.clone());
    nested_spec.explicit_binary = Some(prober);
    nested_spec.verification = PiBinaryVerification::PinnedSha256(sha);
    nested_spec.agent_dir = Some(nested_agent.clone());
    nested_spec.session = PiSessionTarget::Persistent {
        session_file: nested_own_sess.clone(),
        session_dir: Some(nested_sessions),
    };
    nested_spec.sandbox = PiSandboxPolicy {
        workspace_root: Some(ws),
        data_dir: Some(nested_data),
        agent_dir: Some(nested_agent),
        session_file: Some(nested_own_sess.clone()),
        loopback_proxy_port: Some(45123),
        ..PiSandboxPolicy::default()
    };

    let nested_proc = PiProcess::spawn(&nested_spec, None).expect("spawn nested-deny prober");
    assert_eq!(
        probe(&nested_proc, "read", &nested_wt_secret).await["ok"],
        false
    );
    assert_eq!(
        probe(&nested_proc, "read", &nested_other_sess).await["ok"],
        false
    );
    assert_eq!(
        probe(&nested_proc, "write", &nested_agent_models).await["ok"],
        false
    );
    assert_eq!(
        probe(&nested_proc, "read", &nested_agent_models).await["ok"],
        true
    );
    assert_eq!(
        probe(&nested_proc, "write", &nested_own_sess).await["ok"],
        true
    );
    assert_eq!(probe(&nested_proc, "read", &ws_ok).await["ok"], true);
    nested_proc
        .shutdown_gracefully(Duration::from_secs(2))
        .await;
}

#[tokio::test]
async fn cancel_and_drop_kill_entire_pi_process_tree_leaving_zero_orphans() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).expect("ws");
    let ext = dir.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let pid_file_cancel = ws.join("grandchild_cancel.pid");
    let forker_cancel = dir.path().join("pi-tree-cancel");
    make_executable(
        &forker_cancel,
        &format!(
            "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nwait\n",
            pid_file_cancel.display()
        ),
    );
    let sha_cancel = sha256_file(&forker_cancel).unwrap();
    let mut spec_cancel = PiLaunchSpec::new(ext.clone(), ws.clone());
    spec_cancel.explicit_binary = Some(forker_cancel);
    spec_cancel.verification = PiBinaryVerification::PinnedSha256(sha_cancel);
    if !matches!(
        probe_pi_sandbox_availability(),
        SandboxAvailability::Available
    ) {
        spec_cancel.sandbox.allow_unsandboxed = true;
    }

    let proc_cancel = PiProcess::spawn(&spec_cancel, None).expect("spawn cancel tree");
    let gpid_cancel = wait_for_pid_file(&pid_file_cancel).await;
    assert!(pid_alive(gpid_cancel));
    proc_cancel
        .cancel_and_kill_tree(Duration::from_millis(50))
        .await;
    assert_pid_terminated(gpid_cancel, "cancel_and_kill_tree").await;

    let pid_file_drop = ws.join("grandchild_drop.pid");
    let forker_drop = dir.path().join("pi-tree-drop");
    make_executable(
        &forker_drop,
        &format!(
            "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nwait\n",
            pid_file_drop.display()
        ),
    );
    let sha_drop = sha256_file(&forker_drop).unwrap();
    let mut spec_drop = PiLaunchSpec::new(ext, ws);
    spec_drop.explicit_binary = Some(forker_drop);
    spec_drop.verification = PiBinaryVerification::PinnedSha256(sha_drop);
    if !matches!(
        probe_pi_sandbox_availability(),
        SandboxAvailability::Available
    ) {
        spec_drop.sandbox.allow_unsandboxed = true;
    }

    let proc_drop = PiProcess::spawn(&spec_drop, None).expect("spawn drop tree");
    let gpid_drop = wait_for_pid_file(&pid_file_drop).await;
    assert!(pid_alive(gpid_drop));
    drop(proc_drop);
    assert_pid_terminated(gpid_drop, "PiProcess::drop").await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_sandbox_ignores_sensitive_and_apfs_mixed_case_read_only_paths_and_symlinks() {
    use drivers::pi::sandbox::is_allowed_pi_read_only_path;

    let root = tempdir().expect("tempdir");
    let data_dir = root.path().join("app_data");
    let sessions_dir = data_dir.join("pi/sessions");
    let palaces_dir = data_dir.join("palaces");
    let skills_dir = data_dir.join("pi/skills/allowed");
    let agent_dir = data_dir.join("pi/agent");
    let ws = root.path().join("ws");
    for d in [&sessions_dir, &palaces_dir, &skills_dir, &agent_dir, &ws] {
        fs::create_dir_all(d).unwrap();
    }

    let secret_file = data_dir.join(".noexp_secret");
    let other_session = sessions_dir.join("other_conv.jsonl");
    let palace_note = palaces_dir.join("vault.txt");
    let allowed_skill = skills_dir.join("SKILL.md");
    fs::write(&secret_file, "TOP_SECRET_KEY").unwrap();
    fs::write(&other_session, "OTHER_CONV_TRANSCRIPT").unwrap();
    fs::write(&palace_note, "PALACE_NOTE_SECRET").unwrap();
    fs::write(&allowed_skill, "SKILL_OK").unwrap();

    let session_symlink = ws.join("leak_session_link.jsonl");
    std::os::unix::fs::symlink(&other_session, &session_symlink).unwrap();

    // APFS mixed-case & non-existent tail paths (#132 Finding #4):
    let apfs_mixed_missing_palace = data_dir.join("PALACES/nonexistent_new.txt");
    let apfs_mixed_missing_sess = data_dir.join("PI/sessions/missing_other/session.jsonl");
    let apfs_mixed_existing_palace = data_dir.join("PALACES/vault.txt");
    let dotdot_escape = skills_dir.join("../../../PALACES/nonexistent_new.txt");

    let ext = root.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let mut ro_paths = vec![
        ext.clone(),
        secret_file.clone(),
        other_session.clone(),
        session_symlink.clone(),
        apfs_mixed_missing_palace.clone(),
        apfs_mixed_missing_sess.clone(),
        apfs_mixed_existing_palace.clone(),
        dotdot_escape.clone(),
        data_dir.clone(),
        allowed_skill.clone(),
    ];
    if let Some(home) = kernel::home_dir() {
        ro_paths.push(home.join(".ssh/id_rsa"));
        ro_paths.push(home.join(".SSH/nonexistent_id_ed25519"));
        ro_paths.push(home.join(".Aws/nonexistent_credentials"));
        ro_paths.push(home);
    }

    let policy = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        agent_dir: Some(agent_dir.clone()),
        read_only_paths: ro_paths,
        read_only_workspace: true,
        loopback_proxy_port: Some(45124),
        ..PiSandboxPolicy::default()
    };

    if let Some(home) = kernel::home_dir() {
        for forbidden_ro in [
            &apfs_mixed_missing_palace,
            &apfs_mixed_missing_sess,
            &apfs_mixed_existing_palace,
            &dotdot_escape,
            &home.join(".SSH/nonexistent_id_ed25519"),
            &home.join(".Aws/nonexistent_credentials"),
        ] {
            assert!(
                !is_allowed_pi_read_only_path(forbidden_ro, &policy, &home),
                "APFS mixed-case or .. path MUST be rejected by is_allowed_pi_read_only_path: {}",
                forbidden_ro.display()
            );
        }
    }

    let run_tmp = root.path().join("ro_tmp");
    fs::create_dir_all(&run_tmp).unwrap();
    let profile = build_pi_macos_sandbox_profile(&policy, &run_tmp).expect("render profile");
    for leaked in [
        "other_conv.jsonl",
        "PALACES",
        "nonexistent_id_ed25519",
        "vault.txt",
    ] {
        assert!(
            !profile.contains(leaked),
            "Seatbelt profile must never emit read-allow for '{leaked}': {profile}"
        );
    }
    assert!(
        profile.contains("SKILL.md"),
        "must still allow managed pi/skills/*: {profile}"
    );

    // Synthetic mixed-case nested data_dir under workspace_root (`589-590` regression check):
    let synth_ws = root.path().join("synth_ws");
    fs::create_dir_all(&synth_ws).unwrap();
    let mixed_nested_dd = root.path().join("SYNTH_WS/nested_dd_missing");
    let synth_pol = PiSandboxPolicy {
        workspace_root: Some(synth_ws),
        data_dir: Some(mixed_nested_dd),
        ..PiSandboxPolicy::default()
    };
    let synth_prof = build_pi_macos_sandbox_profile(&synth_pol, &run_tmp).expect("synth profile");
    assert!(
        synth_prof.contains("synth_ws/nested_dd_missing"),
        "mixed-case nested data_dir inside ws must be re-denied in SBPL: {synth_prof}"
    );

    let prober = root.path().join("pi-ro-prober");
    make_executable(&prober, PROBER_SCRIPT);
    let sha = sha256_file(&prober).unwrap();
    let mut spec = PiLaunchSpec::new(ext, ws);
    spec.explicit_binary = Some(prober);
    spec.verification = PiBinaryVerification::PinnedSha256(sha);
    spec.agent_dir = Some(agent_dir);
    spec.sandbox = policy;

    let proc = PiProcess::spawn(&spec, None).expect("spawn confined prober");
    for blocked in [
        &secret_file,
        &other_session,
        &session_symlink,
        &palace_note,
        &apfs_mixed_existing_palace,
    ] {
        let res = probe(&proc, "read", blocked).await;
        assert_eq!(
            res["ok"],
            false,
            "sandbox must deny reading {} even via mixed-case read_only_paths: {res}",
            blocked.display()
        );
    }
    assert_eq!(probe(&proc, "read", &allowed_skill).await["ok"], true);
    proc.shutdown_gracefully(Duration::from_secs(2)).await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_sandbox_refuses_sensitive_workspace_roots_and_blocks_mixed_case_secret_filenames() {
    let root = tempdir().expect("tempdir");
    let run_tmp = root.path().join("run_tmp");
    let data_dir = root.path().join("app_data");
    let sessions_dir = data_dir.join("pi/sessions");
    let scratch_dir = data_dir.join("pi/scratch");
    let managed_wt_root = data_dir.join("worktrees");
    let managed_wt_a = managed_wt_root.join("fanout-a");
    let managed_wt_b = managed_wt_root.join("fanout-b");
    let managed_doc_leaf = data_dir.join("Documents/noexp/2026-12-05/proj-abc");
    let worktrees_parent = root.path().join("repo/.worktrees");
    let child_wt = worktrees_parent.join("wt-child");
    let ws = root.path().join("ws_case");
    for d in [
        &run_tmp,
        &sessions_dir,
        &scratch_dir,
        &managed_wt_a,
        &managed_wt_b,
        &managed_doc_leaf,
        &child_wt,
        &ws,
    ] {
        fs::create_dir_all(d).unwrap();
    }
    let wt_a_note = managed_wt_a.join("note.txt");
    let wt_b_secret = managed_wt_b.join("sibling.txt");
    fs::write(&wt_a_note, "OWN_WT").unwrap();
    fs::write(&wt_b_secret, "SIBLING_WT").unwrap();

    let mut forbidden_ws = vec![
        data_dir.clone(),
        sessions_dir,
        data_dir.join("cua-driver"),
        data_dir.join("unknown_state"),
        data_dir.join("Documents"),
        data_dir.join("Documents/noexp"),
        data_dir.join("Palaces/x"),
        data_dir.join("PI/sessions/c1"),
        data_dir.join("Worktrees"),
        managed_wt_root,
        worktrees_parent,
    ];
    if let Some(home) = kernel::home_dir() {
        forbidden_ws.extend([home.join(".ssh"), home.join(".ssh/keys"), home.join(".aws")]);
    }
    for bad_ws in &forbidden_ws {
        let bad_policy = PiSandboxPolicy {
            workspace_root: Some(bad_ws.clone()),
            data_dir: Some(data_dir.clone()),
            ..PiSandboxPolicy::default()
        };
        let err = build_pi_macos_sandbox_profile(&bad_policy, &run_tmp).unwrap_err();
        assert_eq!(err.code(), "PI-006", "ws={}: {err}", bad_ws.display());
    }

    for allowed_ws in [&scratch_dir, &managed_wt_a, &managed_doc_leaf, &child_wt] {
        let ok_policy = PiSandboxPolicy {
            workspace_root: Some(allowed_ws.clone()),
            data_dir: Some(data_dir.clone()),
            ..PiSandboxPolicy::default()
        };
        build_pi_macos_sandbox_profile(&ok_policy, &run_tmp).expect("allowed managed workspace");
    }

    let ext = root.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();
    let prober = root.path().join("pi-case-prober");
    make_executable(&prober, PROBER_SCRIPT);
    let sha = sha256_file(&prober).unwrap();
    let mut spec = PiLaunchSpec::new(ext, managed_wt_a.clone());
    spec.explicit_binary = Some(prober);
    spec.verification = PiBinaryVerification::PinnedSha256(sha);
    spec.sandbox = PiSandboxPolicy {
        workspace_root: Some(managed_wt_a),
        data_dir: Some(data_dir),
        ..PiSandboxPolicy::default()
    };

    let wt_a_secret = spec.cwd.join(".NOEXP_SECRET");
    let wt_a_palace = spec.cwd.join(".NoExP_PaLaCe_Alpha.SeCrEt");
    let wt_a_db = spec.cwd.join("APP.DB-WAL");
    for (p, v) in [
        (&wt_a_secret, "UPPER_SECRET"),
        (&wt_a_palace, "MIXED_PALACE"),
        (&wt_a_db, "UPPER_DB"),
    ] {
        fs::write(p, v).unwrap();
    }

    let proc = PiProcess::spawn(&spec, None).expect("spawn worktree+case prober");
    assert_eq!(probe(&proc, "read", &wt_a_note).await["ok"], true);
    for target in [&wt_b_secret, &wt_a_secret, &wt_a_palace, &wt_a_db] {
        let res = probe(&proc, "read", target).await;
        assert_eq!(
            res["ok"],
            false,
            "Seatbelt MUST block {}: {res}",
            target.display()
        );
    }
    proc.shutdown_gracefully(Duration::from_secs(2)).await;
}

#[test]
fn linux_bwrap_large_repo_and_property_tests_enforce_confinement_and_prefix_guards() {
    use drivers::pi::sandbox::{
        build_pi_linux_bwrap_args, collect_protected_files_bounded, is_allowed_pi_read_only_path,
        is_under_denied_prefix,
    };

    let root = tempdir().expect("tempdir");
    let home = root.path().join("fake_home");
    let ssh = home.join(".ssh");
    let run_tmp = root.path().join("run_tmp");
    let data_dir = root.path().join("data");
    let agent_dir = data_dir.join("pi/agent");
    let sessions_root = data_dir.join("pi/sessions");
    let conv1_dir = sessions_root.join("conv-1");
    let conv2_dir = sessions_root.join("conv-2");
    let ws = root.path().join("workspace");
    let pi_bin = root.path().join("pi-bin");
    for d in [&ssh, &run_tmp, &agent_dir, &conv1_dir, &conv2_dir, &ws] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(&pi_bin, b"bin").unwrap();
    fs::write(agent_dir.join("auth.json"), b"{}\n").unwrap();
    let conv1_sess = conv1_dir.join("session.jsonl");
    let conv2_sess = conv2_dir.join("session.jsonl");
    fs::write(&conv1_sess, b"{}\n").unwrap();
    fs::write(&conv2_sess, b"{}\n").unwrap();

    let ws_sec = ws.join(".NoExP_SeCrEt");
    let ws_db = ws.join("app.db");
    fs::write(&ws_sec, b"sec").unwrap();
    fs::write(&ws_db, b"db").unwrap();

    // 1. allow_outbound_network == false + loopback_proxy_port: Some requires valid proxy_uds_path (#132 #1b)!
    let conflict_policy = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        loopback_proxy_port: Some(41234),
        allow_outbound_network: false,
        ..PiSandboxPolicy::default()
    };
    assert_eq!(
        build_pi_linux_bwrap_args(&conflict_policy, &run_tmp, &home, &pi_bin, &[])
            .unwrap_err()
            .code(),
        "PI-006"
    );
    let uds_file = root.path().join("proxy.sock");
    fs::write(&uds_file, b"").unwrap();
    let plan_uds_pol = PiSandboxPolicy {
        proxy_uds_path: Some(uds_file.clone()),
        read_only_workspace: true,
        ..conflict_policy.clone()
    };
    let plan_bwrap = build_pi_linux_bwrap_args(&plan_uds_pol, &run_tmp, &home, &pi_bin, &[])
        .expect("Linux Plan mode with UDS proxy bridge succeeds");
    let uds_canon = fs::canonicalize(&uds_file).unwrap();
    assert!(plan_bwrap.iter().any(|a| a == "--unshare-net"));
    assert!(plan_bwrap
        .windows(3)
        .any(|w| w[0] == "--bind" && Path::new(&w[1]) == uds_canon));
    assert_eq!(
        drivers::pi::pi_linux_uds_relay_env(&plan_uds_pol),
        Some((uds_canon.to_string_lossy().into_owned(), "41234".into()))
    );
    let bad_uds_in_ssh = PiSandboxPolicy {
        proxy_uds_path: Some(ssh.join("forged.sock")),
        ..conflict_policy
    };
    fs::write(ssh.join("forged.sock"), b"").unwrap();
    assert_eq!(
        build_pi_linux_bwrap_args(&bad_uds_in_ssh, &run_tmp, &home, &pi_bin, &[])
            .unwrap_err()
            .code(),
        "PI-006"
    );

    // 2. Shared flat `sessions/flat.jsonl` or dir with sibling `.jsonl` -> fail-closed PI-006!
    let flat_sess = sessions_root.join("flat.jsonl");
    fs::write(&flat_sess, b"{}\n").unwrap();
    let sib = conv1_dir.join("other.jsonl");
    fs::write(&sib, b"{}\n").unwrap();
    for bad_sess in [&flat_sess, &conv1_sess] {
        let bad_pol = PiSandboxPolicy {
            workspace_root: Some(ws.clone()),
            data_dir: Some(data_dir.clone()),
            session_file: Some(bad_sess.clone()),
            allow_outbound_network: true,
            ..PiSandboxPolicy::default()
        };
        assert_eq!(
            build_pi_linux_bwrap_args(&bad_pol, &run_tmp, &home, &pi_bin, &[])
                .unwrap_err()
                .code(),
            "PI-006"
        );
    }
    fs::remove_file(sib).unwrap();

    // 3. Offline + isolated session dir + >2,048-entry workspace with secrets in node_modules/.git/target (#132 #7)!
    let nm_dir = ws.join("node_modules/pkg");
    let git_dir = ws.join(".git/hooks");
    let tgt_dir = ws.join("target/debug");
    let tail_dir = ws.join("zzzz_after_2048");
    for d in [&nm_dir, &git_dir, &tgt_dir, &tail_dir] {
        fs::create_dir_all(d).unwrap();
    }
    for bucket in 0..23 {
        let sub = ws.join(format!("src_{bucket:02}"));
        fs::create_dir_all(&sub).unwrap();
        for idx in 0..100 {
            fs::write(sub.join(format!("f_{idx:03}.txt")), b"ok").unwrap();
        }
    }
    let nm_sec = nm_dir.join(".noexp_secret");
    let git_palace = git_dir.join(".noexp_palace_git.secret");
    let tgt_db = tgt_dir.join("app.db-wal");
    let tail_sec = tail_dir.join(".NOEXP_SECRET.bak");
    let tail_db = tail_dir.join("noexp_workspace.db");
    for p in [&nm_sec, &git_palace, &tgt_db, &tail_sec, &tail_db] {
        fs::write(p, b"secret").unwrap();
    }

    // Fail-closed bound check when entry cap is exceeded (#132 #7):
    let cap_err = collect_protected_files_bounded(&ws, true, &[], 128, &mut Vec::new())
        .expect_err("exceeding bwrap scan entry bound must fail closed");
    assert_eq!(cap_err.code(), "PI-006", "{cap_err}");

    let isolated_pol = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        agent_dir: Some(agent_dir),
        session_file: Some(conv1_sess),
        read_only_workspace: true,
        loopback_proxy_port: None,
        allow_outbound_network: false,
        ..PiSandboxPolicy::default()
    };
    let bwrap_args = build_pi_linux_bwrap_args(
        &isolated_pol,
        &run_tmp,
        &home,
        &pi_bin,
        &["--mode".into(), "rpc".into()],
    )
    .expect("valid isolated bwrap args on 2,300+ file repo");
    assert!(bwrap_args.iter().any(|a| a == "--unshare-net"));
    let conv1_canon = fs::canonicalize(&conv1_dir).unwrap();
    let conv2_canon = fs::canonicalize(&conv2_dir).unwrap();
    let sessions_canon = fs::canonicalize(&sessions_root).unwrap();
    assert!(bwrap_args
        .windows(3)
        .any(|w| w[0] == "--bind" && Path::new(&w[1]) == conv1_canon));
    assert!(!bwrap_args.iter().any(|a| Path::new(a) == conv2_canon));
    assert!(!bwrap_args
        .windows(3)
        .any(|w| w[0] == "--bind" && Path::new(&w[1]) == sessions_canon));
    for secret_path in [
        &ws_sec,
        &ws_db,
        &nm_sec,
        &git_palace,
        &tgt_db,
        &tail_sec,
        &tail_db,
    ] {
        let masked = fs::canonicalize(secret_path).unwrap();
        assert!(
            bwrap_args
                .windows(3)
                .any(|w| w[0] == "--ro-bind" && w[1] == "/dev/null" && Path::new(&w[2]) == masked),
            "expected /dev/null mask for {}: {bwrap_args:?}",
            masked.display()
        );
    }

    // 4. Writable `ws == home` where `home/.config/gcloud` parent `.config` does NOT yet exist:
    assert!(!home.join(".config").exists());
    let home_ws_pol = PiSandboxPolicy {
        workspace_root: Some(home.clone()),
        data_dir: Some(data_dir.clone()),
        allow_outbound_network: true,
        ..PiSandboxPolicy::default()
    };
    let home_args = build_pi_linux_bwrap_args(&home_ws_pol, &run_tmp, &home, &pi_bin, &[]).unwrap();
    let gcloud_expected = fs::canonicalize(&home).unwrap().join(".config/gcloud");
    assert!(home_args
        .windows(2)
        .any(|w| w[0] == "--tmpfs" && Path::new(&w[1]) == gcloud_expected));

    // 5. Property checks: `is_under_denied_prefix` non-Normal fail-closed + 150 secret/DB case mutations!
    for p in ["/tmp/a/../b", "/tmp/./b"] {
        assert!(is_under_denied_prefix(Path::new(p), Path::new("/tmp/x")));
    }
    #[cfg(any(target_os = "macos", windows))]
    assert!(is_under_denied_prefix(
        Path::new("/Users/Alice/.SSH/id_ed25519"),
        Path::new("/Users/alice/.ssh")
    ));

    let mut rng: u64 = 0x517C_C1B7_2722_0A95;
    let mut next_u64 = || {
        rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = (rng ^ (rng >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let templates = [
        ".noexp_secret",
        ".noexp_secret.tmp",
        ".noexp_palace_vault1.secret",
        "noexp_workspace.db",
        "noexp_workspace.db-wal",
        "app.db",
        "app.db-shm",
    ];
    for idx in 0..150 {
        let mutated: String = templates[idx % templates.len()]
            .chars()
            .map(|c| {
                if c.is_ascii_alphabetic() && (next_u64() & 1 == 1) {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect();
        assert!(!is_allowed_pi_read_only_path(
            &ws.join(&mutated),
            &isolated_pol,
            &home
        ));
    }

    // 6. Property check over 64 generated leaf slugs for isolated worktrees:
    let other_dd = root.path().join("other_data");
    let wt_shared = data_dir.join("worktrees");
    fs::create_dir_all(&wt_shared).unwrap();
    let eval_wt = |ws_path: PathBuf, def_dd: Option<PathBuf>| {
        let pol = PiSandboxPolicy {
            workspace_root: Some(ws_path),
            data_dir: Some(data_dir.clone()),
            default_data_dir: def_dd,
            allow_outbound_network: true,
            ..PiSandboxPolicy::default()
        };
        build_pi_linux_bwrap_args(&pol, &run_tmp, &home, &pi_bin, &[])
    };
    assert_eq!(
        eval_wt(wt_shared.clone(), None).unwrap_err().code(),
        "PI-006"
    );
    let shared_canon = fs::canonicalize(&wt_shared).unwrap();
    for idx in 0..64 {
        let slug = format!("wt-{idx:02x}-{:08x}", next_u64() as u32);
        let own_wt = wt_shared.join(&slug);
        let foreign_wt = other_dd.join("worktrees").join(&slug);
        fs::create_dir_all(&own_wt).unwrap();
        fs::create_dir_all(&foreign_wt).unwrap();
        let own_args = eval_wt(own_wt.clone(), None).expect("isolated managed worktree allowed");
        let own_canon = fs::canonicalize(&own_wt).unwrap();
        assert!(own_args
            .windows(3)
            .any(|w| w[0] == "--bind" && Path::new(&w[1]) == own_canon));
        assert!(!own_args
            .windows(3)
            .any(|w| w[0] == "--bind" && Path::new(&w[1]) == shared_canon));
        assert_eq!(
            eval_wt(foreign_wt, Some(other_dd.clone()))
                .unwrap_err()
                .code(),
            "PI-006"
        );
    }
}
