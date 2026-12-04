//! 职责：通过真实子进程验证 `drivers::pi::sandbox` 的环境净化、强制安全启动参数、macOS Seatbelt 沙箱（禁读 `.noexp_secret`/`.noexp_palace_*.secret`/`~/.ssh`）与取消时整棵进程树零孤儿回收。
//! 边界与依赖：位于 `crates/drivers/tests`，全部测试均在独立 `tempdir` 内执行真实进程，零触碰用户真实目录或钥匙串。
//! 核心不变量/约束：环境变量白名单零凭据泄漏；`Plan` 模式只读工作区不可写；即使 `.noexp_secret` 位于工作区内仍被内核级沙箱阻断读取；`cancel_and_kill_tree` 与 `Drop` 均消灭后台孙进程。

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

fn make_executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write peer");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod 0755");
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

line = sys.stdin.buffer.readline().decode("utf-8")
req = json.loads(line)
resp = {
    "id": req.get("id"),
    "type": "response",
    "command": req.get("type"),
    "success": True,
    "data": {
        "argv": sys.argv[1:],
        "envKeys": sorted(list(os.environ.keys())),
        "piOffline": os.environ.get("PI_OFFLINE"),
        "noProxy": os.environ.get("NO_PROXY"),
    },
}
sys.stdout.buffer.write(json.dumps(resp).encode("utf-8") + b"\n")
sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&inspector).expect("hash inspector");

    // 1. Forbidden extra_env keys MUST fail closed with PI-006 before spawning.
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

    // 2. Valid spawn clears inherited secrets (including NOEXP_TEST_MODE / NOEXP_SECRET_BACKEND!) and passes mandatory flags.
    let mut spec = PiLaunchSpec::new(ext.clone(), ws.clone());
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
            "missing required flag {required} in {argv:?}"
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
            " confined pi inherited internal env var {key}"
        );
        assert!(
            !upper.contains("SECRET") && !upper.contains("TOKEN") && !upper.contains("API_KEY"),
            "confined pi inherited credential-like env var {key}"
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
        .join("Library")
        .join("Application Support")
        .join("ai.noexp.workspace.gray");
    let data_dir = root.path().join("app_data");
    let agent_dir = data_dir.join("pi").join("agent");
    let sessions_dir = data_dir.join("pi").join("sessions");
    let ws = root.path().join("workspace");
    fs::create_dir_all(&ssh_dir).expect("ssh dir");
    fs::create_dir_all(&gray_support).expect("gray support dir");
    fs::create_dir_all(&agent_dir).expect("agent dir");
    fs::create_dir_all(&sessions_dir).expect("sessions dir");
    fs::create_dir_all(&ws).expect("ws dir");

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

    fs::write(&data_secret, "DATA_MAIN_SECRET").unwrap();
    fs::write(&data_palace, "DATA_PALACE_SECRET").unwrap();
    fs::write(&data_db, "SQLITE_DB_SECRET").unwrap();
    fs::write(&ws_secret, "WS_MAIN_SECRET").unwrap();
    fs::write(&ws_palace, "WS_PALACE_SECRET").unwrap();
    fs::write(&ws_ok, "ALLOWED_WORKSPACE_FILE").unwrap();
    fs::write(&own_sess, "{\"type\":\"session\",\"version\":3}\n").unwrap();
    fs::write(&collision_sess, "COLLISION_CONV_10_SECRET").unwrap();
    fs::write(&other_sess, "OTHER_SESSION_SECRET").unwrap();
    fs::write(&gray_file, "SIBLING_BUILD_DATA_SECRET").unwrap();

    // Also check real ~/.ssh path blocking (only stat/open read inside Seatbelt — never writes to real ~/.ssh!).
    let real_home_ssh = kernel::home_dir().map(|h| h.join(".ssh"));

    let ext = root.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let prober = root.path().join("pi-sandbox-prober");
    make_executable(
        &prober,
        r#"#!/usr/bin/env python3
import json, os, sys

while True:
    raw = sys.stdin.buffer.readline()
    if not raw:
        break
    req = json.loads(raw.decode("utf-8"))
    cid = req.get("id")
    op = req.get("op")
    target = req.get("target")
    try:
        if op == "read":
            with open(target, "rb") as f:
                data = f.read().decode("utf-8", "replace")
            res = {"ok": True, "data": data}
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
    out = {"id": cid, "type": "response", "command": req.get("type"), "success": True, "data": res}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&prober).expect("hash prober");

    // Verify profile builder directly includes trailing secret regex rules & loopback port rule.
    let sample_policy = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        default_data_dir: None,
        agent_dir: Some(agent_dir.clone()),
        session_file: Some(own_sess.clone()),
        read_only_paths: vec![ext.clone()],
        read_only_workspace: true,
        loopback_proxy_port: Some(45123),
        allow_outbound_network: false,
        allow_unsandboxed: false,
        hook_active: false,
    };
    let sample_run_tmp = root.path().join("sample_tmp");
    fs::create_dir_all(&sample_run_tmp).unwrap();
    let rendered =
        build_pi_macos_sandbox_profile(&sample_policy, &sample_run_tmp).expect("profile");
    assert!(rendered.contains("localhost:45123"));
    assert!(rendered.contains("[Nn][Oo][Ee][Xx][Pp]_[Ss][Ee][Cc][Rr][Ee][Tt]"));
    assert!(rendered.contains("[Nn][Oo][Ee][Xx][Pp]_[Pp][Aa][Ll][Aa][Cc][Ee]_"));

    // Spawn in Plan mode (`read_only_workspace = true`).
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
        read_only_paths: Vec::new(),
        read_only_workspace: true,
        loopback_proxy_port: Some(45123),
        allow_outbound_network: false,
        allow_unsandboxed: false,
        hook_active: false,
    };

    let plan_proc = PiProcess::spawn(&plan_spec, None).expect("spawn plan sandboxed prober");
    assert!(plan_proc.is_sandboxed());

    async fn probe(proc: &PiProcess, op: &str, path: PathBuf) -> Value {
        let target = path.to_string_lossy().into_owned();
        let resp = proc
            .send_command(
                "probe",
                json!({ "op": op, "target": target }),
                Duration::from_secs(5),
            )
            .await
            .expect("probe rpc");
        resp.data.unwrap_or(Value::Null)
    }

    // Allowed reads: own workspace file & own session file.
    let ok_ws = probe(&plan_proc, "read", ws_ok.clone()).await;
    assert_eq!(ok_ws["ok"], true, "{ok_ws}");
    assert_eq!(ok_ws["data"], "ALLOWED_WORKSPACE_FILE");

    let ok_sess = probe(&plan_proc, "read", own_sess.clone()).await;
    assert_eq!(ok_sess["ok"], true, "{ok_sess}");

    // Blocked reads: .noexp_secret (both in data_dir AND inside workspace!), .noexp_palace_*.secret,
    // SQLite DB, sibling session, prefix-collision conv-10.jsonl, and sibling build data dir.
    for (label, forbidden) in [
        ("data_dir .noexp_secret", data_secret),
        ("data_dir .noexp_palace_*.secret", data_palace),
        ("data_dir sqlite db", data_db),
        ("workspace .noexp_secret", ws_secret.clone()),
        ("workspace .noexp_palace_*.secret", ws_palace),
        ("sibling session", other_sess),
        ("prefix-collision conv-10.jsonl", collision_sess),
        ("sibling gray build data dir", gray_file),
    ] {
        let blocked = probe(&plan_proc, "read", forbidden).await;
        assert_eq!(
            blocked["ok"], false,
            "macOS sandbox MUST block reading {label}: {blocked}"
        );
    }

    if let Some(ssh) = real_home_ssh {
        if ssh.exists() {
            let blocked_ssh = probe(&plan_proc, "listdir", ssh).await;
            assert_eq!(
                blocked_ssh["ok"], false,
                "macOS sandbox MUST block listing real ~/.ssh: {blocked_ssh}"
            );
        }
    }

    // Plan mode MUST block workspace writes while still allowing own session file writes.
    let blocked_plan_write = probe(&plan_proc, "write", ws.join("plan_forbidden.txt")).await;
    assert_eq!(
        blocked_plan_write["ok"], false,
        "Plan mode must block workspace writes: {blocked_plan_write}"
    );
    assert!(!ws.join("plan_forbidden.txt").exists());

    let allowed_sess_write = probe(&plan_proc, "write", own_sess.clone()).await;
    assert_eq!(
        allowed_sess_write["ok"], true,
        "Own session file must remain writable: {allowed_sess_write}"
    );
    plan_proc.shutdown_gracefully(Duration::from_secs(2)).await;

    // Writable workspace (`Yolo` mode) permits ordinary workspace writes, STILL blocks `.noexp_secret` writes!
    let mut yolo_spec = plan_spec;
    yolo_spec.sandbox.read_only_workspace = false;
    let yolo_proc = PiProcess::spawn(&yolo_spec, None).expect("spawn yolo sandboxed prober");
    let ok_write = probe(&yolo_proc, "write", ws.join("yolo_ok.txt")).await;
    assert_eq!(ok_write["ok"], true, "{ok_write}");
    let blocked_secret_write = probe(&yolo_proc, "write", ws_secret).await;
    assert_eq!(
        blocked_secret_write["ok"], false,
        "Even writable workspace must block writing .noexp_secret: {blocked_secret_write}"
    );
    yolo_proc.shutdown_gracefully(Duration::from_secs(2)).await;

    // 3. Nested sensitive directories strictly inside `workspace_root`:
    //    `<ws>/.worktrees/sibling/secret.txt` AND `<ws>/nested_data` (with `agent_dir` + `session_file` inside `nested_data`!).
    let nested_wt_dir = ws.join(".worktrees").join("sibling");
    let nested_data = ws.join("nested_data");
    let nested_agent = nested_data.join("pi").join("agent");
    let nested_sessions = nested_data.join("pi").join("sessions");
    fs::create_dir_all(&nested_wt_dir).unwrap();
    fs::create_dir_all(&nested_agent).unwrap();
    fs::create_dir_all(&nested_sessions).unwrap();

    let nested_wt_secret = nested_wt_dir.join("secret.txt");
    let nested_other_sess = nested_sessions.join("other.jsonl");
    let nested_own_sess = nested_sessions.join("own.jsonl");
    let nested_agent_models = nested_agent.join("models.json");
    fs::write(&nested_wt_secret, "NESTED_WORKTREE_SECRET").unwrap();
    fs::write(&nested_other_sess, "NESTED_OTHER_SESSION_SECRET").unwrap();
    fs::write(&nested_own_sess, "{\"type\":\"session\",\"version\":3}\n").unwrap();
    fs::write(&nested_agent_models, "{\"providers\":{}}\n").unwrap();

    let mut nested_spec = PiLaunchSpec::new(ext.clone(), ws.clone());
    nested_spec.explicit_binary = Some(prober);
    nested_spec.verification = PiBinaryVerification::PinnedSha256(sha);
    nested_spec.agent_dir = Some(nested_agent.clone());
    nested_spec.session = PiSessionTarget::Persistent {
        session_file: nested_own_sess.clone(),
        session_dir: Some(nested_sessions),
    };
    nested_spec.sandbox = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(nested_data.clone()),
        default_data_dir: None,
        agent_dir: Some(nested_agent),
        session_file: Some(nested_own_sess.clone()),
        read_only_paths: Vec::new(),
        read_only_workspace: false,
        loopback_proxy_port: Some(45123),
        allow_outbound_network: false,
        allow_unsandboxed: false,
        hook_active: false,
    };

    let nested_proc = PiProcess::spawn(&nested_spec, None).expect("spawn nested-deny prober");
    let blocked_nested_wt = probe(&nested_proc, "read", nested_wt_secret).await;
    assert_eq!(
        blocked_nested_wt["ok"], false,
        "macOS sandbox MUST block <ws>/.worktrees/sibling/secret.txt: {blocked_nested_wt}"
    );
    let blocked_nested_other = probe(&nested_proc, "read", nested_other_sess).await;
    assert_eq!(
        blocked_nested_other["ok"], false,
        "macOS sandbox MUST block sibling session inside <ws>/nested_data: {blocked_nested_other}"
    );
    let blocked_models_overwrite = probe(&nested_proc, "write", nested_agent_models.clone()).await;
    assert_eq!(
        blocked_models_overwrite["ok"], false,
        "agent_dir/models.json must remain read-only even inside <ws>: {blocked_models_overwrite}"
    );
    let ok_nested_models = probe(&nested_proc, "read", nested_agent_models).await;
    assert_eq!(ok_nested_models["ok"], true, "{ok_nested_models}");
    let ok_nested_own_sess = probe(&nested_proc, "write", nested_own_sess).await;
    assert_eq!(ok_nested_own_sess["ok"], true, "{ok_nested_own_sess}");
    let ok_nested_ws_file = probe(&nested_proc, "read", ws_ok).await;
    assert_eq!(ok_nested_ws_file["ok"], true, "{ok_nested_ws_file}");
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

    // Also verify synchronous `Drop` of `PiProcess` kills the entire process group immediately.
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
async fn macos_sandbox_ignores_sensitive_and_appdata_read_only_paths_and_symlinks() {
    let root = tempdir().expect("tempdir");
    let data_dir = root.path().join("app_data");
    let sessions_dir = data_dir.join("pi").join("sessions");
    let skills_dir = data_dir.join("pi").join("skills").join("allowed");
    let agent_dir = data_dir.join("pi").join("agent");
    let ws = root.path().join("ws");
    fs::create_dir_all(&sessions_dir).unwrap();
    fs::create_dir_all(&skills_dir).unwrap();
    fs::create_dir_all(&agent_dir).unwrap();
    fs::create_dir_all(&ws).unwrap();

    let secret_file = data_dir.join(".noexp_secret");
    let other_session = sessions_dir.join("other_conv.jsonl");
    let allowed_skill = skills_dir.join("SKILL.md");
    fs::write(&secret_file, "TOP_SECRET_KEY").unwrap();
    fs::write(&other_session, "OTHER_CONV_TRANSCRIPT").unwrap();
    fs::write(&allowed_skill, "SKILL_OK").unwrap();

    let session_symlink = ws.join("leak_session_link.jsonl");
    std::os::unix::fs::symlink(&other_session, &session_symlink).unwrap();

    let ext = root.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let mut ro_paths = vec![
        ext.clone(),
        secret_file.clone(),
        other_session.clone(),
        session_symlink.clone(),
        data_dir.clone(),
        allowed_skill.clone(),
    ];
    if let Some(home) = kernel::home_dir() {
        ro_paths.push(home.join(".ssh").join("id_rsa"));
        ro_paths.push(home.join(".aws").join("credentials"));
        ro_paths.push(home);
    }

    let policy = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        default_data_dir: None,
        agent_dir: Some(agent_dir.clone()),
        session_file: None,
        read_only_paths: ro_paths.clone(),
        read_only_workspace: true,
        loopback_proxy_port: Some(45124),
        allow_outbound_network: false,
        allow_unsandboxed: false,
        hook_active: false,
    };

    let run_tmp = root.path().join("ro_tmp");
    fs::create_dir_all(&run_tmp).unwrap();
    let profile = build_pi_macos_sandbox_profile(&policy, &run_tmp).expect("render profile");
    assert!(
        !profile.contains("other_conv.jsonl"),
        "Seatbelt profile must never emit read-allow for <data_dir>/pi/sessions/*: {profile}"
    );
    assert!(
        profile.contains("SKILL.md"),
        "Seatbelt profile must still allow managed <data_dir>/pi/skills/*: {profile}"
    );

    let prober = root.path().join("pi-ro-prober");
    make_executable(
        &prober,
        r#"#!/usr/bin/env python3
import json, sys

while True:
    raw = sys.stdin.buffer.readline()
    if not raw:
        break
    req = json.loads(raw.decode("utf-8"))
    target = req.get("target")
    try:
        with open(target, "rb") as f:
            data = f.read().decode("utf-8", "replace")
        res = {"ok": True, "data": data}
    except Exception as exc:
        res = {"ok": False, "err": str(exc)}
    out = {"id": req.get("id"), "type": "response", "command": req.get("type"), "success": True, "data": res}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&prober).unwrap();
    let mut spec = PiLaunchSpec::new(ext, ws);
    spec.explicit_binary = Some(prober);
    spec.verification = PiBinaryVerification::PinnedSha256(sha);
    spec.agent_dir = Some(agent_dir);
    spec.sandbox = policy;

    let proc = PiProcess::spawn(&spec, None).expect("spawn confined prober");
    for blocked in [&secret_file, &other_session, &session_symlink] {
        let resp = proc
            .send_command(
                "probe",
                json!({ "target": blocked.to_string_lossy() }),
                Duration::from_secs(5),
            )
            .await
            .expect("probe blocked");
        assert_eq!(
            resp.data.as_ref().and_then(|d| d["ok"].as_bool()),
            Some(false),
            "sandbox must deny reading {} even when injected into read_only_paths: {:?}",
            blocked.display(),
            resp.data
        );
    }
    let ok_resp = proc
        .send_command(
            "probe",
            json!({ "target": allowed_skill.to_string_lossy() }),
            Duration::from_secs(5),
        )
        .await
        .expect("probe allowed skill");
    assert_eq!(
        ok_resp.data.as_ref().and_then(|d| d["ok"].as_bool()),
        Some(true)
    );
    proc.shutdown_gracefully(Duration::from_secs(2)).await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_sandbox_refuses_sensitive_workspace_roots_and_blocks_mixed_case_secret_filenames() {
    let root = tempdir().expect("tempdir");
    let run_tmp = root.path().join("run_tmp");
    let data_dir = root.path().join("app_data");
    let sessions_dir = data_dir.join("pi").join("sessions");
    let scratch_dir = data_dir.join("pi").join("scratch");
    let managed_wt_root = data_dir.join("worktrees");
    let managed_wt_a = managed_wt_root.join("fanout-a");
    let managed_wt_b = managed_wt_root.join("fanout-b");
    let managed_doc_leaf = data_dir.join("Documents/noexp/2026-12-05/proj-abc");
    let repo_dir = root.path().join("repo");
    let worktrees_parent = repo_dir.join(".worktrees");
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
        sessions_dir.clone(),
        data_dir.join("cua-driver"),
        data_dir.join("unknown_state"),
        data_dir.join("Documents"),
        data_dir.join("Documents/noexp"),
        data_dir.join("Palaces/x"),
        data_dir.join("PI/sessions/c1"),
        data_dir.join("Worktrees"),
        managed_wt_root.clone(),
        worktrees_parent.clone(),
    ];
    if let Some(home) = kernel::home_dir() {
        forbidden_ws.push(home.join(".ssh"));
        forbidden_ws.push(home.join(".ssh").join("keys"));
        forbidden_ws.push(home.join(".aws"));
    }
    for bad_ws in &forbidden_ws {
        let bad_policy = PiSandboxPolicy {
            workspace_root: Some(bad_ws.clone()),
            data_dir: Some(data_dir.clone()),
            ..PiSandboxPolicy::default()
        };
        let err = build_pi_macos_sandbox_profile(&bad_policy, &run_tmp)
            .expect_err("sensitive workspace_root must fail closed");
        assert_eq!(err.code(), "PI-006", "ws={}: {err}", bad_ws.display());
    }

    for allowed_ws in [&scratch_dir, &managed_wt_a, &managed_doc_leaf, &child_wt] {
        let ok_policy = PiSandboxPolicy {
            workspace_root: Some(allowed_ws.clone()),
            data_dir: Some(data_dir.clone()),
            ..PiSandboxPolicy::default()
        };
        build_pi_macos_sandbox_profile(&ok_policy, &run_tmp)
            .expect("managed scratch and isolated child worktree must remain allowed");
    }

    let ext = root.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();
    let prober = root.path().join("pi-case-prober");
    make_executable(
        &prober,
        "#!/usr/bin/env python3\nimport json, sys\nfor raw in sys.stdin.buffer:\n    req = json.loads(raw.decode('utf-8'))\n    try:\n        with open(req['target'], 'rb') as f: res = {'ok': True, 'len': len(f.read())}\n    except Exception as exc: res = {'ok': False, 'err': str(exc)}\n    sys.stdout.buffer.write(json.dumps({'id': req.get('id'), 'type': 'response', 'command': req.get('type'), 'success': True, 'data': res}).encode('utf-8') + b'\\n')\n    sys.stdout.buffer.flush()\n",
    );
    let sha = sha256_file(&prober).unwrap();
    let mut spec = PiLaunchSpec::new(ext, managed_wt_a.clone());
    spec.explicit_binary = Some(prober);
    spec.verification = PiBinaryVerification::PinnedSha256(sha);
    spec.sandbox = PiSandboxPolicy {
        workspace_root: Some(managed_wt_a),
        data_dir: Some(data_dir),
        read_only_workspace: false,
        allow_outbound_network: false,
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
    let own_resp = proc
        .send_command(
            "probe",
            json!({ "target": wt_a_note.to_string_lossy() }),
            Duration::from_secs(5),
        )
        .await
        .expect("probe own wt");
    assert_eq!(
        own_resp.data.as_ref().and_then(|d| d["ok"].as_bool()),
        Some(true),
        "Seatbelt must allow own managed worktree file: {:?}",
        own_resp.data
    );
    for target in [&wt_b_secret, &wt_a_secret, &wt_a_palace, &wt_a_db] {
        let resp = proc
            .send_command(
                "probe",
                json!({ "target": target.to_string_lossy() }),
                Duration::from_secs(5),
            )
            .await
            .expect("probe");
        assert_eq!(
            resp.data.as_ref().and_then(|d| d["ok"].as_bool()),
            Some(false),
            "Seatbelt MUST block sibling worktree & mixed-case secret/DB {}: {:?}",
            target.display(),
            resp.data
        );
    }
    proc.shutdown_gracefully(Duration::from_secs(2)).await;
}

#[test]
fn linux_bwrap_and_property_tests_enforce_network_isolated_sessions_and_case_insensitive_secrets() {
    use drivers::pi::sandbox::{build_pi_linux_bwrap_args, is_allowed_pi_read_only_path};

    let root = tempdir().expect("tempdir");
    let home = root.path().join("fake_home");
    let ssh = home.join(".ssh");
    let run_tmp = root.path().join("run_tmp");
    let data_dir = root.path().join("data");
    let agent_dir = data_dir.join("pi").join("agent");
    let sessions_root = data_dir.join("pi").join("sessions");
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

    // Seed protected files inside workspace (mixed case!) to verify /dev/null bind masking.
    let ws_sec = ws.join(".NoExP_SeCrEt");
    let ws_db = ws.join("app.db");
    fs::write(&ws_sec, b"sec").unwrap();
    fs::write(&ws_db, b"db").unwrap();

    // 1. allow_outbound_network == false + loopback_proxy_port: Some -> fail-closed PI-006!
    let conflict_policy = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        loopback_proxy_port: Some(41234),
        allow_outbound_network: false,
        ..PiSandboxPolicy::default()
    };
    let net_err =
        build_pi_linux_bwrap_args(&conflict_policy, &run_tmp, &home, &pi_bin, &[]).unwrap_err();
    assert_eq!(net_err.code(), "PI-006", "{net_err}");

    // 2. Shared flat `sessions/conv-1.jsonl` or dir with sibling `.jsonl` -> fail-closed PI-006!
    let flat_sess = sessions_root.join("flat.jsonl");
    fs::write(&flat_sess, b"{}\n").unwrap();
    for bad_sess in [&flat_sess, &{
        let sib = conv1_dir.join("other.jsonl");
        fs::write(&sib, b"{}\n").unwrap();
        conv1_sess.clone()
    }] {
        let bad_pol = PiSandboxPolicy {
            workspace_root: Some(ws.clone()),
            data_dir: Some(data_dir.clone()),
            session_file: Some(bad_sess.clone()),
            allow_outbound_network: true,
            ..PiSandboxPolicy::default()
        };
        let err = build_pi_linux_bwrap_args(&bad_pol, &run_tmp, &home, &pi_bin, &[]).unwrap_err();
        assert_eq!(err.code(), "PI-006", "{err}");
    }
    fs::remove_file(conv1_dir.join("other.jsonl")).unwrap();

    // 3. Offline (`allow_outbound_network == false`, `loopback_proxy_port: None`) + isolated session dir:
    //    emits `--unshare-net`, binds ONLY `conv-1`, never binds `sessions` or `conv-2`, and masks `.NoExP_SeCrEt` & `app.db`!
    let isolated_pol = PiSandboxPolicy {
        workspace_root: Some(ws.clone()),
        data_dir: Some(data_dir.clone()),
        agent_dir: Some(agent_dir.clone()),
        session_file: Some(conv1_sess.clone()),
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
    .expect("valid isolated bwrap args");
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
    for masked in [
        fs::canonicalize(&ws_sec).unwrap(),
        fs::canonicalize(&ws_db).unwrap(),
    ] {
        assert!(
            bwrap_args
                .windows(3)
                .any(|w| w[0] == "--ro-bind" && w[1] == "/dev/null" && Path::new(&w[2]) == masked),
            "expected /dev/null mask for {}: {bwrap_args:?}",
            masked.display()
        );
    }

    // 4. Writable `ws == home` where `home/.config/gcloud` parent `.config` does NOT yet exist on disk:
    //    bwrap MUST still emit `--tmpfs` + `--remount-ro` for nested missing-parent sensitive dirs!
    assert!(!home.join(".config").exists());
    let home_ws_pol = PiSandboxPolicy {
        workspace_root: Some(home.clone()),
        data_dir: Some(data_dir.clone()),
        read_only_workspace: false,
        allow_outbound_network: true,
        ..PiSandboxPolicy::default()
    };
    let home_args = build_pi_linux_bwrap_args(&home_ws_pol, &run_tmp, &home, &pi_bin, &[]).unwrap();
    let gcloud_expected = fs::canonicalize(&home).unwrap().join(".config/gcloud");
    assert!(
        home_args
            .windows(2)
            .any(|w| w[0] == "--tmpfs" && Path::new(&w[1]) == gcloud_expected),
        "missing-parent nested sensitive dir must still be masked: {home_args:?}"
    );

    // 5. Property check (150 generated random case mutations + suffixes over secret & DB filenames):
    let mut rng: u64 = 0x517C_C1B7_2722_0A95;
    let mut next_u64 = || {
        rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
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
        let base = templates[idx % templates.len()];
        let mutated: String = base
            .chars()
            .map(|c| {
                if c.is_ascii_alphabetic() && (next_u64() & 1 == 1) {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect();
        let candidate = ws.join(&mutated);
        assert!(
            !is_allowed_pi_read_only_path(&candidate, &isolated_pol, &home),
            "case-mutated protected filename '{mutated}' must NEVER pass read_only_paths filter"
        );
    }

    // 6. Property check over 64 generated leaf slugs: `<data_dir>/worktrees/<slug>` allowed & sibling-isolated,
    //    while `<data_dir>/worktrees` and `<other_data_dir>/worktrees/<slug>` always fail closed (`PI-006`).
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
