//! Fail-first integration tests for R13 (`workspace_glob`, `workspace_grep`, `workspace_edit_file`).
//! Exercises real files, real `.gitignore`, real symlinks, real `SqliteStore`, and real `RunGroundingLedger`.

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use tokio::sync::watch;

use core::guard::grounding::RunGroundingLedger;
use core::guard::AskGate;
use core::run::concurrency::{extract_resource_lock_key_scoped, ResourceLockScope};
use core::run::grounding_gate::audit_completion_claims_with_mode;
use core::tools::spec::{response_tools, workspace_tool_specs};
use core::tools::{
    execute_workspace_edit_file, execute_workspace_glob, execute_workspace_grep,
    execute_workspace_read_file, WorkspaceEditArgs, WorkspaceGlobArgs, WorkspaceGrepArgs,
    WorkspaceReadArgs, WorkspaceToolContext, WORKSPACE_EDIT_TOOL_NAME, WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
};
use kernel::{AskDecision, EventSink, PermissionMode, RunEvent, ToolCallRequest};
use store::SqliteStore;

fn make_ctx<'a>(
    root: &'a std::path::Path,
    conv_id: &'a str,
    mode: PermissionMode,
    cfg: &'a kernel::GlobalConfig,
    store: &'a SqliteStore,
    gate: &'a AskGate,
    sink: Arc<dyn EventSink>,
    cancel_rx: watch::Receiver<bool>,
) -> WorkspaceToolContext<'a> {
    WorkspaceToolContext {
        workspace_root: root,
        conversation_id: conv_id,
        run_id: "run-r13",
        permission_mode: mode,
        config: cfg,
        store,
        ask_gate: gate,
        workspace_host: None,
        sink,
        cancel_rx,
    }
}

#[test]
fn r13_specs_lock_keys_and_responses_schema() {
    let specs = workspace_tool_specs();
    let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
    for expected in [
        "workspace_read_file",
        "workspace_write_file",
        "workspace_terminal_exec",
        WORKSPACE_GLOB_TOOL_NAME,
        WORKSPACE_GREP_TOOL_NAME,
        WORKSPACE_EDIT_TOOL_NAME,
    ] {
        assert!(names.contains(&expected), "missing tool spec {expected}");
    }
    let tools = response_tools(&specs);
    assert_eq!(tools.len(), specs.len());
    for (spec, tool) in specs.iter().zip(&tools) {
        assert_eq!(tool["type"], "function");
        assert_eq!(tool["name"], spec.name);
        assert_eq!(tool["description"], spec.description);
        assert_eq!(tool["parameters"], spec.parameters);
    }

    // Read-only tools take no lock; without a known root they only follow earlier writes in their
    // batch (BATCH-ORDER-02). A write takes its actual workspace lock after resolving the directory.
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "1".into(),
                name: WORKSPACE_GLOB_TOOL_NAME.into(),
                arguments: r#"{"pattern":"**/*.rs"}"#.into(),
            },
            &ResourceLockScope {
                conversation_id: "conv-1",
                ..ResourceLockScope::default()
            },
        ),
        Some("order-read:workspace:conv:conv-1".to_string())
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "2".into(),
                name: WORKSPACE_GREP_TOOL_NAME.into(),
                arguments: r#"{"pattern":"fn main"}"#.into(),
            },
            &ResourceLockScope {
                conversation_id: "conv-1",
                ..ResourceLockScope::default()
            },
        ),
        Some("order-read:workspace:conv:conv-1".to_string())
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "3".into(),
                name: WORKSPACE_EDIT_TOOL_NAME.into(),
                arguments: r#"{"path":"a.rs","old_string":"a","new_string":"b"}"#.into(),
            },
            &ResourceLockScope {
                conversation_id: "conv-1",
                ..ResourceLockScope::default()
            },
        ),
        // BATCH-ORDER-01: ordered within its batch, without a lock.
        Some("order:workspace:conv:conv-1".to_string())
    );
}

#[test]
fn r13a_glob_and_grep_respect_gitignore_sandbox_sensitive_paths_and_plan_mode() {
    let outside = tempfile::tempdir().expect("outside dir");
    fs::write(
        outside.path().join("secret_outside.txt"),
        "OUTSIDE_LEAK_TOKEN\n",
    )
    .expect("outside file");

    let dir = tempfile::tempdir().expect("ws dir");
    let root = dir.path();
    fs::create_dir_all(root.join("src")).expect("src");
    fs::create_dir_all(root.join("ignored_dir")).expect("ignored_dir");
    fs::create_dir_all(root.join(".git")).expect(".git");
    fs::create_dir_all(root.join(".worktrees/wt1")).expect(".worktrees");
    fs::create_dir_all(root.join(".ssh")).expect(".ssh");
    fs::create_dir_all(root.join(".hidden_dir")).expect(".hidden_dir");

    fs::write(root.join(".gitignore"), "ignored_dir/\n*.log\n").expect(".gitignore");
    fs::write(
        root.join("src/older.rs"),
        "pub fn alpha() { /* FINDME_TOKEN */ }\n",
    )
    .expect("older");
    std::thread::sleep(Duration::from_millis(30));
    fs::write(
        root.join("src/newer.rs"),
        "pub fn beta() { /* FINDME_TOKEN */ }\n",
    )
    .expect("newer");
    fs::write(root.join("ignored_dir/skip.rs"), "FINDME_TOKEN\n").expect("skip");
    fs::write(root.join("debug.log"), "FINDME_TOKEN\n").expect("log");
    fs::write(root.join(".git/config"), "FINDME_TOKEN\n").expect("git config");
    fs::write(root.join(".worktrees/wt1/dup.rs"), "FINDME_TOKEN\n").expect("worktree");
    fs::write(root.join(".env"), "API_SECRET=FINDME_TOKEN\n").expect(".env");
    fs::write(root.join(".env.local"), "LOCAL_SECRET=FINDME_TOKEN\n").expect(".env.local");
    fs::write(root.join(".ssh/id_rsa"), "PRIVATE_KEY FINDME_TOKEN\n").expect("id_rsa");
    fs::write(root.join("cert.pem"), "PEM_KEY FINDME_TOKEN\n").expect("cert.pem");
    fs::write(
        root.join(".hidden_dir/visible_when_hidden.txt"),
        "HIDDEN_OK\n",
    )
    .expect("hidden");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.path().join("secret_outside.txt"),
            root.join("src/escape_link.rs"),
        )
        .expect("symlink");
    }

    let store = SqliteStore::open_in_memory().expect("sqlite");
    let conv = store
        .create_conversation(Some("R13a".into()), None, None)
        .expect("conv");
    let cfg = store.get_config().expect("cfg");
    let gate = AskGate::new();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_tx, rx) = watch::channel(false);
    let ctx = make_ctx(
        root,
        &conv.id,
        PermissionMode::Plan,
        &cfg,
        &store,
        &gate,
        sink,
        rx,
    );

    // 1. workspace_glob in Plan mode succeeds without Ask, sorted by mtime desc, skipping gitignore/sensitive/escape
    let glob_out = execute_workspace_glob(
        &ctx,
        WorkspaceGlobArgs {
            pattern: "**/*.rs".to_string(),
            base_dir: None,
            max_results: None,
            include_hidden: true,
        },
    )
    .expect("glob rs");
    assert_eq!(
        glob_out.files,
        vec!["src/newer.rs".to_string(), "src/older.rs".to_string()]
    );
    assert!(!glob_out.truncated);

    // 2. Even with `include_hidden: true` and `**/*`, sensitive files & .git/.worktrees/escape links never appear
    let glob_all = execute_workspace_glob(
        &ctx,
        WorkspaceGlobArgs {
            pattern: "**/*".to_string(),
            base_dir: None,
            max_results: None,
            include_hidden: true,
        },
    )
    .expect("glob all");
    for forbidden in [
        ".env",
        ".env.local",
        ".ssh/id_rsa",
        "cert.pem",
        ".git/config",
        ".worktrees/wt1/dup.rs",
        "src/escape_link.rs",
        "ignored_dir/skip.rs",
        "debug.log",
    ] {
        assert!(
            !glob_all.files.iter().any(|f| f == forbidden),
            "forbidden file leaked in glob: {forbidden} (got {:?})",
            glob_all.files
        );
    }
    assert!(glob_all
        .files
        .iter()
        .any(|f| f == ".hidden_dir/visible_when_hidden.txt"));

    // 3. Path traversal in base_dir or pattern is rejected with GRD-030 / GRD-031
    let err_trav = execute_workspace_glob(
        &ctx,
        WorkspaceGlobArgs {
            pattern: "*".to_string(),
            base_dir: Some("../".to_string()),
            max_results: None,
            include_hidden: false,
        },
    )
    .expect_err("traversal base_dir must fail");
    assert_eq!(err_trav.code(), "GRD-030");

    let err_ssh = execute_workspace_glob(
        &ctx,
        WorkspaceGlobArgs {
            pattern: "*".to_string(),
            base_dir: Some(".ssh".to_string()),
            max_results: None,
            include_hidden: true,
        },
    )
    .expect_err("sensitive base_dir must fail");
    assert_eq!(err_ssh.code(), "GRD-031");

    // 4. workspace_grep never leaks sensitive/ignored/outside files
    let grep_out = execute_workspace_grep(
        &ctx,
        WorkspaceGrepArgs {
            pattern: "FINDME_TOKEN|OUTSIDE_LEAK_TOKEN".to_string(),
            base_dir: None,
            glob: None,
            fixed_strings: false,
            case_insensitive: false,
            context_lines: Some(1),
            max_matches: None,
        },
    )
    .expect("grep");
    let matched_paths: Vec<&str> = grep_out.matches.iter().map(|m| m.path.as_str()).collect();
    assert_eq!(
        matched_paths.len(),
        2,
        "only src/newer.rs and src/older.rs should match, got {matched_paths:?}"
    );
    assert!(matched_paths.contains(&"src/newer.rs"));
    assert!(matched_paths.contains(&"src/older.rs"));
}

#[test]
fn r13b_edit_file_enforces_read_before_edit_uniqueness_atomic_write_and_ledger() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let dir = tempfile::tempdir().expect("ws dir");
        let root = dir.path();
        fs::create_dir_all(root.join("src")).expect("src");
        let target_file = root.join("src/lib.rs");
        fs::write(
            &target_file,
            "fn one() -> i32 { 1 }\nfn dup() -> i32 { 1 }\n",
        )
        .expect("write");

        let store = SqliteStore::open_in_memory().expect("sqlite");
        let conv = store
            .create_conversation(Some("R13b".into()), None, None)
            .expect("conv");
        let cfg = store.get_config().expect("cfg");
        let gate = AskGate::new();
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
        let (_tx, rx) = watch::channel(false);
        let ledger = Mutex::new(RunGroundingLedger::new());

        // 1. Plan mode rejects edit with PRM-010
        let plan_ctx = make_ctx(
            root,
            &conv.id,
            PermissionMode::Plan,
            &cfg,
            &store,
            &gate,
            Arc::clone(&sink),
            rx.clone(),
        );
        let err_plan = execute_workspace_edit_file(
            &plan_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "fn one() -> i32 { 1 }".into(),
                new_string: "fn one() -> i32 { 2 }".into(),
                replace_all: false,
            },
        )
        .await
        .expect_err("plan mode must reject edit");
        assert_eq!(err_plan.code(), "PRM-010");

        // 2. Unread file in YOLO mode fails unconditionally with GRD-040
        let auto_ctx = make_ctx(
            root,
            &conv.id,
            PermissionMode::Yolo,
            &cfg,
            &store,
            &gate,
            Arc::clone(&sink),
            rx.clone(),
        );
        let err_unread = execute_workspace_edit_file(
            &auto_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "fn one() -> i32 { 1 }".into(),
                new_string: "fn one() -> i32 { 2 }".into(),
                replace_all: false,
            },
        )
        .await
        .expect_err("unread edit must fail GRD-040");
        assert_eq!(err_unread.code(), "GRD-040");

        // 3. workspace_read_file + ledger record unlocks editing
        let _read = execute_workspace_read_file(
            &auto_ctx,
            WorkspaceReadArgs {
                path: "src/lib.rs".into(),
                start_line: None,
                max_lines: None,
            },
        )
        .expect("read");
        ledger
            .lock()
            .expect("lock")
            .record_read_file(root, std::path::Path::new("src/lib.rs"))
            .expect("record read");

        // 4. Reject empty old_string & no-op
        assert!(execute_workspace_edit_file(
            &auto_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: String::new(),
                new_string: "x".into(),
                replace_all: false,
            },
        )
        .await
        .is_err());
        assert!(execute_workspace_edit_file(
            &auto_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "fn one()".into(),
                new_string: "fn one()".into(),
                replace_all: false,
            },
        )
        .await
        .is_err());

        // 5. 0 matches -> WKS-020
        let err_missing = execute_workspace_edit_file(
            &auto_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "NOT_PRESENT".into(),
                new_string: "X".into(),
                replace_all: false,
            },
        )
        .await
        .expect_err("0 matches -> WKS-020");
        assert_eq!(err_missing.code(), "WKS-020");

        // 6. >1 matches without replace_all -> WKS-021
        let err_ambig = execute_workspace_edit_file(
            &auto_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "-> i32 { 1 }".into(),
                new_string: "-> i32 { 9 }".into(),
                replace_all: false,
            },
        )
        .await
        .expect_err("multi match -> WKS-021");
        assert_eq!(err_ambig.code(), "WKS-021");

        // 7. Unique surgical edit succeeds, updates disk atomically, records ledger, returns diff stats
        let edited = execute_workspace_edit_file(
            &auto_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "fn one() -> i32 { 1 }".into(),
                new_string: "fn one() -> i32 {\n    42\n}".into(),
                replace_all: false,
            },
        )
        .await
        .expect("unique edit");
        assert_eq!(edited.replacements, 1);
        assert!(edited.lines_added >= 3);
        assert!(edited.lines_removed >= 1);
        assert!(edited.diff_preview.contains("-fn one() -> i32 { 1 }"));
        assert!(edited.diff_preview.contains("+    42"));
        let disk = fs::read_to_string(&target_file).expect("read disk");
        assert!(disk.contains("42"));
        assert!(ledger.lock().expect("lock").has_edited("src/lib.rs"));

        // Verify grounding_gate accepts edited claim now
        let audit = audit_completion_claims_with_mode(
            "Updated `src/lib.rs` with new logic.",
            &ledger.lock().expect("lock"),
            false,
        );
        assert!(
            audit.passed,
            "expected grounded claim, got {:?}",
            audit.grounding_warnings
        );

        // 8. Supervised mode routes edit through AskGate
        let sup_gate = Arc::new(AskGate::new());
        let sup_gate_bg = Arc::clone(&sup_gate);
        let sup_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                let _ =
                    sup_gate_bg.resolve_with_decision(&req.request_id, AskDecision::ApproveOnce);
            }
        });
        let sup_ctx = make_ctx(
            root,
            &conv.id,
            PermissionMode::Collaborate,
            &cfg,
            &store,
            &sup_gate,
            sup_sink,
            rx,
        );
        let replaced_all = execute_workspace_edit_file(
            &sup_ctx,
            &ledger,
            WorkspaceEditArgs {
                path: "src/lib.rs".into(),
                old_string: "i32".into(),
                new_string: "i64".into(),
                replace_all: true,
            },
        )
        .await
        .expect("replace_all in supervised");
        assert_eq!(replaced_all.replacements, 2);
        let disk2 = fs::read_to_string(&target_file).expect("read disk2");
        assert_eq!(disk2.matches("i64").count(), 2);
    });
}

#[test]
fn r13c_binary_oversize_skip_stored_output_offload_and_bounded_nfa_regex() {
    let dir = tempfile::tempdir().expect("ws dir");
    let root = dir.path();
    fs::create_dir_all(root.join("data")).expect("data");

    // Binary file with NUL in first 8 KiB
    let mut bin = b"NEEDLE_BINARY\0\x01\x02".to_vec();
    bin.extend_from_slice(b"NEEDLE_AFTER_NUL");
    fs::write(root.join("data/blob.bin"), bin).expect("bin");

    // > 5 MiB text file (should be skipped)
    let big_line = "NEEDLE_HUGE ".repeat(1024);
    let mut big_buf = String::with_capacity(5 * 1024 * 1024 + 65536);
    while big_buf.len() <= 5 * 1024 * 1024 + 1024 {
        big_buf.push_str(&big_line);
        big_buf.push('\n');
    }
    fs::write(root.join("data/huge.txt"), big_buf).expect("huge");

    // Many matching lines so total output > 2400 chars triggers StoredOutput offload
    let mut many = String::new();
    for i in 1..=80 {
        many.push_str(&format!("line_{i:03}: NEEDLE_NORMAL payload_{:040}\n", i));
    }
    fs::write(root.join("data/normal.txt"), many).expect("normal");

    let store = SqliteStore::open_in_memory().expect("sqlite");
    let conv = store
        .create_conversation(Some("R13c".into()), None, None)
        .expect("conv");
    let cfg = store.get_config().expect("cfg");
    let gate = AskGate::new();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_tx, rx) = watch::channel(false);
    let ctx = make_ctx(
        root,
        &conv.id,
        PermissionMode::Plan,
        &cfg,
        &store,
        &gate,
        sink,
        rx,
    );

    let out = execute_workspace_grep(
        &ctx,
        WorkspaceGrepArgs {
            pattern: "NEEDLE_".to_string(),
            base_dir: None,
            glob: None,
            fixed_strings: false,
            case_insensitive: false,
            context_lines: Some(0),
            max_matches: Some(100),
        },
    )
    .expect("grep normal");
    assert!(out.matches.iter().all(|m| m.path == "data/normal.txt"));
    assert!(out.truncated, "oversized grep output must truncate inline");
    let ref_id = out
        .stored_output_id
        .expect("oversized grep must store StoredOutput ref");
    let stored = store
        .get_stored_output_for_conversation(&conv.id, &ref_id)
        .expect("conversation-scoped stored output exists");
    assert!(stored.content.contains("line_080: NEEDLE_NORMAL"));

    // Bounded NFA rejects giant compiled regex promptly without hanging
    let t0 = SystemTime::now();
    let redos_res = execute_workspace_grep(
        &ctx,
        WorkspaceGrepArgs {
            pattern: "(a{200}){200}".to_string(),
            base_dir: None,
            glob: None,
            fixed_strings: false,
            case_insensitive: false,
            context_lines: None,
            max_matches: None,
        },
    );
    assert!(redos_res.is_err(), "oversized NFA regex must be rejected");
    assert!(t0.elapsed().expect("elapsed") < Duration::from_secs(2));
}

#[test]
fn model_file_tools_use_the_workspace_editor_file_boundary() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let profile = tempfile::tempdir().expect("temporary app data");
        let workspace = profile.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        let store = SqliteStore::open_with_secret_mode(
            profile.path().join("app.sqlite"),
            store::SecretBackendMode::File,
        )
        .expect("real SQLite");
        let conversation = store
            .create_conversation(None, None, None)
            .expect("conversation");
        let cfg = store.get_config().expect("global config");
        let asks = AskGate::new();
        let events: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
        let (_tx, rx) = watch::channel(false);
        let context = make_ctx(
            &workspace,
            &conversation.id,
            PermissionMode::Yolo,
            &cfg,
            &store,
            &asks,
            events,
            rx,
        );
        let write = |path: &str, content: String| {
            let context = &context;
            let path = path.to_owned();
            async move {
                core::tools::authorize_workspace_write(context, &path, false)
                    .await
                    .and_then(|()| {
                        core::tools::write_authorized_file(
                            context,
                            core::tools::WorkspaceWriteArgs { path, content },
                        )
                    })
            }
        };
        let read = |path: &str| {
            execute_workspace_read_file(
                &context,
                WorkspaceReadArgs {
                    path: path.into(),
                    start_line: None,
                    max_lines: None,
                },
            )
        };
        fs::write(workspace.join("binary"), b"binary\0payload").unwrap();
        assert!(read("binary").is_err());
        assert!(write("binary", "new text".into()).await.is_err());
        assert_eq!(
            fs::read(workspace.join("binary")).unwrap(),
            b"binary\0payload"
        );
        let bytes = "x".repeat(5 * 1024 * 1024 + 1);
        assert!(write("too-big", bytes).await.is_err());
        assert!(!workspace.join("too-big").exists());
        let shared = profile.path().join("external.txt");
        fs::write(&shared, "outside data").unwrap();
        fs::hard_link(&shared, workspace.join("shared.txt")).unwrap();
        assert!(read("shared.txt").is_err());
        assert!(write("shared.txt", "unexpected".into()).await.is_err());
        assert_eq!(fs::read_to_string(&shared).unwrap(), "outside data");
        write("new/nested/development.txt", "one\ntwo\n".into())
            .await
            .expect("existing recursive-create contract");
        let abs = workspace.join("new/nested/development.txt");
        let lines = execute_workspace_read_file(
            &context,
            WorkspaceReadArgs {
                path: abs.to_str().unwrap().to_owned(),
                start_line: Some(2),
                max_lines: Some(1),
            },
        )
        .expect("absolute target within scope");
        assert_eq!(lines.content, "two");

        let ledger = Mutex::new(RunGroundingLedger::new());
        ledger
            .lock()
            .unwrap()
            .record_read_file(&workspace, std::path::Path::new("shared.txt"))
            .expect("record an observed path");
        let patch = execute_workspace_edit_file(
            &context,
            &ledger,
            WorkspaceEditArgs {
                path: "shared.txt".into(),
                old_string: "outside".into(),
                new_string: "updated".into(),
                replace_all: false,
            },
        )
        .await;
        assert!(patch.is_err());
        assert_eq!(fs::read_to_string(&shared).unwrap(), "outside data");
    })
}

#[test]
fn grep_admits_normal_text_and_excludes_binary_and_shared_files() {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path().join("project");
    fs::create_dir(&root).unwrap();
    let store = SqliteStore::open_with_secret_mode(
        profile.path().join("workspace.db"),
        store::SecretBackendMode::File,
    )
    .unwrap();
    let conv = store.create_conversation(None, None, None).unwrap();
    let cfg = store.get_config().unwrap();
    let gate = AskGate::new();
    let (_tx, rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let ctx = make_ctx(
        &root,
        &conv.id,
        PermissionMode::Plan,
        &cfg,
        &store,
        &gate,
        sink,
        rx,
    );
    let outside = profile.path().join("archive");
    fs::write(&outside, "real match in excluded file").unwrap();
    fs::hard_link(&outside, root.join("shared.txt")).unwrap();
    let mut binary = vec![b'x'; 9000];
    binary.extend_from_slice(b"\0real match");
    fs::write(root.join("binary.txt"), binary).unwrap();
    fs::write(root.join("visible.txt"), "real match in workspace").unwrap();
    let found = execute_workspace_grep(
        &ctx,
        WorkspaceGrepArgs {
            pattern: "real match".into(),
            base_dir: None,
            glob: None,
            fixed_strings: true,
            case_insensitive: false,
            context_lines: None,
            max_matches: None,
        },
    )
    .unwrap();
    let names: Vec<_> = found
        .matches
        .iter()
        .map(|result| result.path.as_str())
        .collect();
    assert_eq!(names, ["visible.txt"]);
}

#[test]
fn windows_separators_in_patterns_and_relative_paths_resolve_like_forward_slashes() {
    let dir = tempfile::tempdir().expect("ws dir");
    let root = dir.path();
    fs::create_dir_all(root.join("src/ui")).expect("src/ui");
    fs::write(root.join("src/ui/app.rs"), "pub fn app() {}\n").expect("app.rs");
    fs::write(root.join("src/lib.rs"), "pub fn lib() {}\n").expect("lib.rs");
    let store = SqliteStore::open_in_memory().expect("sqlite");
    let conv = store.create_conversation(None, None, None).expect("conv");
    let cfg = store.get_config().expect("cfg");
    let gate = AskGate::new();
    let (_tx, rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let ctx = make_ctx(
        root,
        &conv.id,
        PermissionMode::Plan,
        &cfg,
        &store,
        &gate,
        sink,
        rx,
    );
    let glob = |pattern: &str| {
        execute_workspace_glob(
            &ctx,
            WorkspaceGlobArgs {
                pattern: pattern.into(),
                base_dir: None,
                max_results: None,
                include_hidden: false,
            },
        )
    };

    assert_eq!(
        glob(r" .\src\ui\*.rs ").expect("backslash glob").files,
        vec!["src/ui/app.rs".to_string()]
    );
    assert_eq!(
        glob(r"src\*.rs").expect("backslash glob").files,
        glob("src/*.rs").expect("slash glob").files
    );
    assert_eq!(
        glob(r"C:\Windows\*").expect_err("drive path").code(),
        "GRD-030"
    );
    assert_eq!(glob(r"\etc\*").expect_err("rooted path").code(), "GRD-030");
    assert_eq!(
        core::guard::grounding::normalize_rel_string(r" .\.\src\ui\app.rs "),
        "src/ui/app.rs"
    );
    assert_eq!(
        core::guard::grounding::normalize_rel_string(r"\\src\lib.rs"),
        "src/lib.rs"
    );
}
