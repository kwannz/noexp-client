//! v0.4.1 Security & Grounding Regression Suite (`crates/core/tests/v041_security_hardening.rs`):
//! 1. All 7 P0 `workspace_sandbox.rs` escapes (separators/subshells/wrappers/quotes/path prefixes,
//!    single `&`, Plan read-only tightening, dangling/intermediate symlinks, `.git/config` read,
//!    unbound `req.cwd`).
//! 2. P1 `plugin_tool.rs` OpenAI/Anthropic `^[a-zA-Z0-9_-]{1,64}$` tool schema & bidirectional map.
//! 3. P1 `workspace_tools.rs` `< 1s` cancel forwarding to `host.cancel_terminal` & 5 MiB read cap.
//! 4. P1 `grounding.rs` spoofed `||` / `--help` / `--no-run` rejection, post-edit invalidation,
//!    and `merge_from`.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core::guard::workspace_sandbox::resolve_terminal_cwd;
use core::guard::{
    check_fixed_command_baseline, evaluate_workspace_action, has_shell_control_operators,
    is_read_only_inspection_command, matches_any_command_prefix, resolve_sandboxed_path, AskGate,
    PermissionVerdict, RunGroundingLedger, WorkspaceAction,
};
use core::tools::plugin_tool::{
    format_plugin_tool_name, is_valid_model_tool_name, PluginToolSnapshot, MAX_PLUGIN_TOOL_NAME_LEN,
};
use core::tools::workspace_tools::MAX_WORKSPACE_READ_BYTES;
use core::tools::{
    execute_authorized_terminal, execute_workspace_read_file, guard_and_build_terminal_policy,
    WorkspaceReadArgs, WorkspaceTerminalArgs, WorkspaceToolContext,
};
use drivers::LocalWorkspaceHost;
use kernel::{
    AppError, AskDecision, EventSink, GlobalConfig, PermissionMode, PluginManifest, PluginRecord,
    PluginStatus, PluginToolInfo, RunEvent, SandboxAvailability, WorkspaceHost,
};
use serde_json::json;
use store::SqliteStore;
use tempfile::tempdir;
use tokio::sync::watch;

#[test]
fn p0_sandbox_blocks_all_seven_command_and_path_escapes() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path();
    fs::create_dir_all(root.join(".git/hooks")).expect("create .git/hooks");
    fs::write(
        root.join(".git/config"),
        "[remote \"origin\"]\nurl = https://pat@example.com\n",
    )
    .expect("write .git/config");
    fs::write(root.join(".git/hooks/pre-commit"), "#!/bin/sh\n").expect("write hook");

    let empty_cfg = GlobalConfig::default();
    let mut cfg = GlobalConfig::default();
    cfg.command_deny_prefixes = vec!["cargo publish:*".to_string(), "git push:*".to_string()];

    // 1. Fixed baseline catches separators, single &, $(...), backticks, sh -c, command, quotes, path prefixes
    //    even with ZERO user-configured deny prefixes!
    for evil in [
        "echo ok & rm -rf /",
        "echo $(rm -rf /)",
        "echo `rm -rf /`",
        r#"sh -c "rm -rf /""#,
        r#"bash -lc '/bin/rm -r -f /tmp/x'"#,
        "command /bin/rm -rf /tmp/x",
        r#""rm" -rf /tmp/x"#,
        r#"\rm --recursive --force /tmp/x"#,
        "/usr/bin/git push origin main -f",
        r#"sh -c "git push --force""#,
        "cat .git/config",
    ] {
        assert!(
            check_fixed_command_baseline(evil).is_some(),
            "Fixed baseline MUST block '{evil}'"
        );
        let verdict = evaluate_workspace_action(
            root,
            PermissionMode::Yolo,
            &empty_cfg,
            &[],
            WorkspaceAction::ExecCommand { command: evil },
        );
        assert!(
            matches!(
                verdict,
                PermissionVerdict::Ask {
                    rule_layer: kernel::RuleLayer::Fixed,
                    suggested_prefix: None,
                    ..
                } | PermissionVerdict::Deny {
                    code: "GRD-030",
                    rule_layer: kernel::RuleLayer::Fixed,
                    ..
                }
            ),
            "YOLO mode MUST Fixed-Ask or outside-workspace Deny '{evil}', got {verdict:?}"
        );
        let plan_verdict = evaluate_workspace_action(
            root,
            PermissionMode::Plan,
            &empty_cfg,
            &[],
            WorkspaceAction::ExecCommand { command: evil },
        );
        assert!(
            matches!(
                plan_verdict,
                PermissionVerdict::Deny {
                    code: "GRD-033",
                    ..
                }
            ),
            "Plan mode MUST deny '{evil}' with GRD-033, got {plan_verdict:?}"
        );
    }

    // 1b. Configured deny prefixes catch chained, subshell, wrapped, and path-prefixed forms
    for denied in [
        "echo ok && cargo publish",
        "echo ok & cargo publish --allow-dirty",
        "echo $(cargo publish)",
        "echo `cargo publish`",
        r#"sh -c "cargo publish""#,
        "/usr/bin/git push origin main",
        "command git push origin main",
    ] {
        assert!(
            matches_any_command_prefix(denied, &cfg.command_deny_prefixes, false),
            "deny prefix list MUST catch '{denied}'"
        );
        let verdict = evaluate_workspace_action(
            root,
            PermissionMode::Yolo,
            &cfg,
            &[],
            WorkspaceAction::ExecCommand { command: denied },
        );
        assert!(
            matches!(
                verdict,
                PermissionVerdict::Deny {
                    code: "GRD-032",
                    ..
                }
            ),
            "deny prefix MUST block '{denied}' even in Auto mode, got {verdict:?}"
        );
    }

    // 2. Single `&` is caught by `has_shell_control_operators`
    assert!(has_shell_control_operators("cargo test & rm foo"));
    assert!(!matches_any_command_prefix(
        "cargo test & rm foo",
        &["cargo test:*".to_string()],
        true
    ));

    // 3. Plan mode read-only inspection tightening
    assert!(is_read_only_inspection_command("git status"));
    assert!(is_read_only_inspection_command("git branch --list"));
    assert!(is_read_only_inspection_command("git diff --stat"));
    assert!(is_read_only_inspection_command("rg pattern src/"));
    for unsafe_plan in [
        "cat /etc/passwd",
        "ls ~",
        "rg secret ../outside",
        "git branch -D main",
        "git branch new-branch",
        "git diff --output=leak.txt",
        "git diff -o leak.txt",
        "rg --pre sh pattern",
        "rg --pre=sh pattern",
        "git -c core.fsmonitor=evil status",
        "/bin/cat README.md",
    ] {
        assert!(
            !is_read_only_inspection_command(unsafe_plan),
            "Plan read-only MUST reject '{unsafe_plan}'"
        );
    }

    // 4. `.git/config` and `.git/hooks` blocked for BOTH read AND write
    let cfg_read = resolve_sandboxed_path(root, Path::new(".git/config"), false)
        .expect_err(".git/config read must be blocked");
    assert_eq!(cfg_read.code(), "GRD-031");
    let hook_read = resolve_sandboxed_path(root, Path::new(".git/hooks/pre-commit"), false)
        .expect_err(".git/hooks read must be blocked");
    assert_eq!(hook_read.code(), "GRD-031");

    // 5. Dangling & intermediate symlinks pointing outside workspace are caught via symlink_metadata
    #[cfg(unix)]
    {
        let outside = tempdir().expect("outside dir");
        let missing_outside_file = outside.path().join("nonexistent_secret.txt");
        let missing_outside_dir = outside.path().join("nonexistent_dir");
        std::os::unix::fs::symlink(&missing_outside_file, root.join("dangling_file"))
            .expect("create dangling file symlink");
        std::os::unix::fs::symlink(&missing_outside_dir, root.join("dangling_dir"))
            .expect("create dangling dir symlink");

        let e1 = resolve_sandboxed_path(root, Path::new("dangling_file"), true)
            .expect_err("dangling symlink outside root must be rejected");
        assert_eq!(e1.code(), "GRD-030");

        let e2 = resolve_sandboxed_path(root, Path::new("dangling_dir/sub/payload.rs"), true)
            .expect_err("intermediate dangling symlink outside root must be rejected");
        assert_eq!(e2.code(), "GRD-030");
    }

    // 6. Unbound workspace rejects arbitrary `req.cwd`
    let unbound_err = resolve_terminal_cwd(None, Some("/tmp"))
        .expect_err("unbound session must reject arbitrary cwd");
    assert_eq!(unbound_err.code(), "GRD-034");
    assert_eq!(resolve_terminal_cwd(None, None).expect("no cwd ok"), None);
    let bound_sub =
        resolve_terminal_cwd(Some(root), Some(".")).expect("bound workspace relative cwd allowed");
    assert!(bound_sub.is_some());
}

#[test]
fn p1_plugin_tool_names_conform_to_openai_and_anthropic_schema_with_bidirectional_lookup() {
    let long_id = "org.example/very-long-mcp-plugin-identifier-name-2026";
    let long_tool = "execute.complex:deeply_nested_remote_analytics_query_operation";
    let formatted = format_plugin_tool_name(long_id, long_tool);
    assert!(
        is_valid_model_tool_name(&formatted),
        "invalid name: {formatted}"
    );
    assert!(formatted.len() <= MAX_PLUGIN_TOOL_NAME_LEN);
    assert!(formatted.starts_with("plugin__"));

    let record = PluginRecord {
        manifest: PluginManifest {
            id: long_id.to_string(),
            name: "Long Plugin".to_string(),
            version: "1.0.0".to_string(),
            description: "Test".to_string(),
            command: "node".to_string(),
            args: vec![],
            entry_path: "index.mjs".to_string(),
            env_allowlist: vec![],
            manifest_hash: "mh".to_string(),
            entry_hash: "eh".to_string(),
        },
        status: PluginStatus::Enabled,
        tools: vec![PluginToolInfo {
            plugin_id: long_id.to_string(),
            name: long_tool.to_string(),
            description: "Run query".to_string(),
            input_schema: json!({ "type": "object", "properties": {} }),
            auto_approve: false,
        }],
        last_error: None,
        updated_at: String::new(),
    };

    let snap = PluginToolSnapshot::from_records(&[record]);
    let found = snap
        .lookup(&formatted)
        .expect("truncated/sanitized qualified name must resolve back to original tool");
    assert_eq!(found.plugin_id, long_id);
    assert_eq!(found.tool_name, long_tool);
}

#[test]
fn p1_workspace_tools_enforce_read_size_cap_and_subsecond_cancel() {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let store = SqliteStore::open_in_memory().expect("store");
        let conv = store.create_conversation(None, None, None).expect("conv");
        let gate = AskGate::new();
        let cfg = GlobalConfig::default();
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // 1. File larger than MAX_WORKSPACE_READ_BYTES (5 MiB) is rejected via metadata before reading
        let huge_path = dir.path().join("huge.bin");
        let file = fs::File::create(&huge_path).expect("create huge file");
        file.set_len(MAX_WORKSPACE_READ_BYTES + 1024)
            .expect("set sparse length");
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let host = LocalWorkspaceHost::new();
        let sandbox_available =
            matches!(host.sandbox_availability(), SandboxAvailability::Available);
        let ctx = WorkspaceToolContext {
            workspace_root: dir.path(),
            conversation_id: &conv.id,
            run_id: "run-v041",
            permission_mode: PermissionMode::Yolo,
            config: &cfg,
            store: &store,
            ask_gate: &gate,
            workspace_host: Some(&host),
            sink,
            cancel_rx,
        };

        let size_err = execute_workspace_read_file(
            &ctx,
            WorkspaceReadArgs {
                path: "huge.bin".to_string(),
                start_line: None,
                max_lines: None,
            },
        )
        .expect_err("oversized file must be rejected before read_to_string");
        assert_eq!(size_err.code(), "WKS-011");

        // 2. Cancelling `cancel_rx` aborts a REAL slow child process in <1s via LocalWorkspaceHost
        let ask_resolver = if sandbox_available {
            None
        } else {
            let gate_clone = gate.clone();
            Some(tokio::spawn(async move {
                loop {
                    if let Some(req) = gate_clone.list_pending().first() {
                        gate_clone
                            .resolve_with_decision(&req.request_id, AskDecision::ApproveOnce)
                            .expect("approve unsandboxed sleep in non-macOS test");
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }))
        };
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _sent = cancel_tx.send(true);
        });
        let slow_cmd = if cfg!(windows) {
            "ping -n 30 127.0.0.1 >nul"
        } else {
            "sleep 30"
        };
        let started = Instant::now();
        let policy = guard_and_build_terminal_policy(&ctx, slow_cmd)
            .await
            .expect("slow command passes the guard");
        let term_err = execute_authorized_terminal(
            &ctx,
            WorkspaceTerminalArgs {
                command: slow_cmd.to_string(),
                timeout_secs: Some(60),
                background: false,
                watch_regex: None,
            },
            policy,
        )
        .await
        .expect_err("cancelled terminal must error");
        if let Some(handle) = ask_resolver {
            handle.await.expect("ask resolver joined");
        }
        assert!(matches!(term_err, AppError::Cancelled(_)));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "cancellation took {:?}",
            started.elapsed()
        );
        assert_eq!(
            host.terminal().active_count(),
            0,
            "real child terminal process must be terminated on cancellation"
        );
    });
}

#[test]
fn p1_grounding_rejects_spoofed_or_dryrun_commands_and_invalidates_after_edit() {
    let mut ledger = RunGroundingLedger::new();

    // Spoofed `||` chains and dry-run/help flags never count as verified passes
    for spoof in [
        "true || cargo test",
        "cargo test || true",
        "cargo test --help",
        "cargo test -h",
        "cargo test --no-run",
        "cargo test -- --list",
        "pnpm test --help",
        "cargo build --help",
        "make -n",
    ] {
        ledger.record_command_result(spoof, 0, "ok");
        assert!(
            !ledger.has_verified_test_run() && !ledger.has_verified_build_or_check(),
            "spoofed command '{spoof}' must NOT count as verified"
        );
    }

    // Real pass -> valid; subsequent file edit -> invalidates stale pass; re-run -> valid again!
    ledger.record_command_result("cargo test -p core", 0, "120 passed");
    ledger.record_command_result("cargo check --workspace", 0, "ok");
    assert!(ledger.has_verified_test_run());
    assert!(ledger.has_verified_build_or_check());

    ledger.record_edited_rel("crates/core/src/lib.rs");
    assert!(
        !ledger.has_verified_test_run(),
        "stale pre-edit test pass MUST be invalidated after file edit"
    );
    assert!(
        !ledger.has_verified_build_or_check(),
        "stale pre-edit build pass MUST be invalidated after file edit"
    );

    ledger.record_command_result("cargo test -p core", 0, "121 passed");
    assert!(ledger.has_verified_test_run());
    assert!(!ledger.has_verified_build_or_check());
}
