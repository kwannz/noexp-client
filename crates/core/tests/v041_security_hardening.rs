//! v0.4.1 Security & Grounding Regression Suite (`crates/core/tests/v041_security_hardening.rs`):
//! 1. All 7 P0 `workspace_sandbox.rs` escapes (separators/subshells/wrappers/quotes/path prefixes,
//!    single `&`, Plan read-only tightening, dangling/intermediate symlinks, `.git/config` read,
//!    unbound `req.cwd`).
//! 2. P1 `plugin_tool.rs` OpenAI/Anthropic `^[a-zA-Z0-9_-]{1,64}$` tool schema & bidirectional map.
//! 3. P1 `workspace_tools.rs` `< 1s` cancel forwarding to `host.cancel_terminal` & 5 MiB read cap.
//! 4. P1 `grounding.rs` spoofed `||` / `--help` / `--no-run` rejection, post-edit invalidation,
//!    and `merge_from`.

use std::fs;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core::guard::workspace_sandbox::resolve_terminal_cwd;
use core::guard::{
    check_fixed_command_baseline, evaluate_workspace_action, has_shell_control_operators,
    is_read_only_inspection_command, matches_any_command_prefix, resolve_sandboxed_path, AskGate,
    PermissionVerdict, RunGroundingLedger, WorkspaceAction,
};
use core::tools::plugin_tool::{
    format_plugin_tool_name, is_valid_model_tool_name, PluginToolSnapshot,
    MAX_PLUGIN_TOOL_NAME_LEN,
};
use core::tools::workspace_tools::MAX_WORKSPACE_READ_BYTES;
use core::tools::{
    execute_workspace_read_file, execute_workspace_terminal_exec, WorkspaceReadArgs,
    WorkspaceTerminalArgs, WorkspaceToolContext,
};
use kernel::{
    AppError, AppResult, EventSink, ExternalCliTool, GitCheckpoint, GlobalConfig, HarnessEvent,
    PermissionMode, PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
    TerminalExecRequest, TerminalExecResult, WorkspaceHost, WorkspaceStatus,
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
    fs::write(root.join(".git/config"), "[remote \"origin\"]\nurl = https://pat@example.com\n")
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
            PermissionMode::Auto,
            &empty_cfg,
            &[],
            WorkspaceAction::ExecCommand { command: evil },
        );
        assert!(
            matches!(verdict, PermissionVerdict::Deny { code: "GRD-033", .. }),
            "Auto mode MUST deny '{evil}' with GRD-033, got {verdict:?}"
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
            PermissionMode::Auto,
            &cfg,
            &[],
            WorkspaceAction::ExecCommand { command: denied },
        );
        assert!(
            matches!(verdict, PermissionVerdict::Deny { code: "GRD-032", .. }),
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
    let bound_sub = resolve_terminal_cwd(Some(root), Some("."))
        .expect("bound workspace relative cwd allowed");
    assert!(bound_sub.is_some());
}

#[test]
fn p1_plugin_tool_names_conform_to_openai_and_anthropic_schema_with_bidirectional_lookup() {
    let long_id = "org.example/very-long-mcp-plugin-identifier-name-2026";
    let long_tool = "execute.complex:deeply_nested_remote_analytics_query_operation";
    let formatted = format_plugin_tool_name(long_id, long_tool);
    assert!(is_valid_model_tool_name(&formatted), "invalid name: {formatted}");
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

struct CancellableSlowHost {
    cancelled_ids: Arc<Mutex<Vec<String>>>,
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl WorkspaceHost for CancellableSlowHost {
    fn inspect_workspace<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        root_path: &'life1 str,
        worktree_path: Option<&'life2 str>,
    ) -> BoxFut<'async_trait, AppResult<WorkspaceStatus>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let root = root_path.to_string();
        let wt = worktree_path.map(ToString::to_string);
        Box::pin(async move {
            Ok(WorkspaceStatus {
                root_path: root,
                worktree_path: wt,
                branch: None,
                is_git_repo: false,
                dirty_count: 0,
                changed_files: vec![],
                context_files: vec![],
                checkpoints: vec![],
            })
        })
    }

    fn create_worktree<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        root_path: &'life1 str,
        branch_name: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<(String, String)>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        let res = (root_path.to_string(), branch_name.to_string());
        Box::pin(async move { Ok(res) })
    }

    fn git_diff<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _cwd: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(String::new()) })
    }

    fn create_checkpoint<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        conversation_id: &'life1 str,
        _cwd: &'life2 str,
        label: &'life3 str,
    ) -> BoxFut<'async_trait, AppResult<GitCheckpoint>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        Self: 'async_trait,
    {
        let cid = conversation_id.to_string();
        let lbl = label.to_string();
        Box::pin(async move {
            Ok(GitCheckpoint {
                id: "cp".to_string(),
                conversation_id: cid,
                label: lbl,
                snapshot_ref: "HEAD".to_string(),
                files_changed: 0,
                created_at: String::new(),
            })
        })
    }

    fn rollback_checkpoint<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _cwd: &'life1 str,
        _snapshot_ref: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(String::new()) })
    }

    fn exec_terminal<'life0, 'life1, 'async_trait>(
        &'life0 self,
        req: &'life1 TerminalExecRequest,
        _on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> BoxFut<'async_trait, AppResult<TerminalExecResult>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let cmd = req.command.clone();
        let exec_id = req.exec_id.clone().unwrap_or_default();
        Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(TerminalExecResult {
                exec_id,
                cwd: String::new(),
                command: cmd,
                exit_code: 0,
                stdout: String::new(),
                stderr: String::new(),
                offloaded_ref_id: None,
                duration_ms: 30_000,
            })
        })
    }

    fn sandbox_availability(&self) -> kernel::SandboxAvailability {
        kernel::SandboxAvailability::Available
    }

    fn cancel_terminal<'life0, 'life1, 'async_trait>(
        &'life0 self,
        exec_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let id = exec_id.to_string();
        let list = Arc::clone(&self.cancelled_ids);
        Box::pin(async move {
            list.lock().expect("lock").push(id);
            Ok(true)
        })
    }

    fn probe_cli_agents<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, AppResult<Vec<ExternalCliTool>>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(vec![]) })
    }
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
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        // 1. File larger than MAX_WORKSPACE_READ_BYTES (5 MiB) is rejected via metadata before reading
        let huge_path = dir.path().join("huge.bin");
        let file = fs::File::create(&huge_path).expect("create huge file");
        file.set_len(MAX_WORKSPACE_READ_BYTES + 1024)
            .expect("set sparse length");
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let host = CancellableSlowHost {
            cancelled_ids: Arc::new(Mutex::new(Vec::new())),
        };
        let ctx = WorkspaceToolContext {
            workspace_root: dir.path(),
            conversation_id: &conv.id,
            run_id: "run-v041",
            permission_mode: PermissionMode::Auto,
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

        // 2. Cancelling `cancel_rx` aborts slow terminal execution in <1s and calls `host.cancel_terminal`
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            let _sent = cancel_tx.send(true);
        });
        let started = Instant::now();
        let term_err = execute_workspace_terminal_exec(
            &ctx,
            WorkspaceTerminalArgs {
                command: "sleep 30".to_string(),
                timeout_secs: Some(60),
            },
        )
        .await
        .expect_err("cancelled terminal must error");
        assert!(matches!(term_err, AppError::Cancelled(_)));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "cancellation took {:?}",
            started.elapsed()
        );
        assert_eq!(
            host.cancelled_ids.lock().expect("lock").len(),
            1,
            "host.cancel_terminal must be called with exec_id"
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

    // `merge_from`: child edit without post-edit test invalidates parent; child with post-edit test preserves validity
    let mut child_only_edit = RunGroundingLedger::new();
    child_only_edit.record_edited_rel("crates/core/src/a.rs");
    ledger.merge_from(&child_only_edit);
    assert!(!ledger.has_verified_test_run());

    let mut child_verified = RunGroundingLedger::new();
    child_verified.record_edited_rel("crates/core/src/b.rs");
    child_verified.record_command_result("cargo test -p core", 0, "ok");
    ledger.merge_from(&child_verified);
    assert!(ledger.has_verified_test_run());
    assert!(ledger.has_edited("crates/core/src/b.rs"));
}
