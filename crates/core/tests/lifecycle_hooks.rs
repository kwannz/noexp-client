//! 职责：验证 `core::guard::hooks` 的工作区 `.noexp/hooks.json` SHA-256 审批、防篡改失效与 `pre_commit` 沙箱执行门禁。
//! 边界与依赖：集成测试，连接真实 `SqliteStore`、真实 `LocalWorkspaceHost` 与真实 `AskGate`。
//! 核心不变量/约束：未审批工作区钩子必须经 `AskGate` 确认；文件变更后旧审批失效（`HOK-002`）；`Plan` 模式拒绝 `pre_commit`（`PRM-012`）。

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;

use core::guard::hooks::{
    approve_workspace_hooks_for_dir, list_workspace_hooks_for_dir, run_pre_commit_hooks,
    HookExecutionContext,
};
use core::guard::AskGate;
use drivers::LocalWorkspaceHost;
use kernel::{AskDecision, EventSink, PermissionMode, RunEvent};
use store::SqliteStore;

#[test]
fn pre_commit_hooks_enforce_sha256_approval_toctou_and_plan_mode() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let ws_dir = tempfile::tempdir().expect("ws");
        let root = ws_dir.path();
        fs::create_dir_all(root.join(".noexp")).expect(".noexp");

        let hooks_v1 = r#"{
            "preCommit": [
                { "command": "echo PRE_COMMIT_OK && touch ./pre_commit_ran", "timeoutSecs": 15 }
            ]
        }"#;
        fs::write(root.join(".noexp/hooks.json"), hooks_v1).expect("hooks v1");

        let store = SqliteStore::open_in_memory().expect("sqlite");
        let conv = store
            .create_conversation(Some("Hooks".into()), None, None)
            .expect("conv");
        let cfg = store.get_config().expect("cfg");
        let host = LocalWorkspaceHost::new();
        let (_cancel_tx, cancel_rx) = watch::channel(false);

        let listed = list_workspace_hooks_for_dir(&store, root, None).expect("list hooks");
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].approved);
        let sha1 = listed[0].config_sha256.clone().expect("sha256");

        let stale_err = approve_workspace_hooks_for_dir(&store, root, None, "0000deadbeef")
            .expect_err("wrong sha must fail");
        assert_eq!(stale_err.code(), "HOK-002");

        let ask_gate = Arc::new(AskGate::new());
        let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            events_sink.lock().expect("lock").push(ev);
        });

        let plan_ctx = HookExecutionContext {
            workspace_root: root,
            data_dir: None,
            conversation_id: &conv.id,
            run_id: "run-plan",
            permission_mode: PermissionMode::Plan,
            config: &cfg,
            store: &store,
            ask_gate: &ask_gate,
            workspace_host: Some(&host),
            sink: Arc::clone(&sink),
            cancel_rx: cancel_rx.clone(),
        };
        let plan_err = run_pre_commit_hooks(&plan_ctx, &["a.rs".into()])
            .await
            .expect_err("Plan mode must block pre_commit");
        assert_eq!(plan_err.code(), "PRM-012");

        let gate_for_task = Arc::clone(&ask_gate);
        let events_for_task = Arc::clone(&events);
        let approver = tokio::spawn(async move {
            for _ in 0..100 {
                let req_id = events_for_task.lock().expect("lock").iter().find_map(|ev| {
                    if let RunEvent::AskRequired(r) = ev {
                        Some(r.request_id.clone())
                    } else {
                        None
                    }
                });
                if let Some(id) = req_id {
                    let _ = gate_for_task.resolve_with_decision(&id, AskDecision::ApproveOnce);
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });

        let yolo_ctx = HookExecutionContext {
            permission_mode: PermissionMode::Yolo,
            run_id: "run-yolo",
            ..plan_ctx
        };
        run_pre_commit_hooks(&yolo_ctx, &["a.rs".into()])
            .await
            .expect("approved pre_commit hook runs in sandbox");
        approver.await.expect("approver");
        assert!(root.join("pre_commit_ran").exists());

        let after_approve = list_workspace_hooks_for_dir(&store, root, None).expect("list");
        assert!(after_approve[0].approved);
        assert_eq!(
            after_approve[0].config_sha256.as_deref(),
            Some(sha1.as_str())
        );

        fs::write(
            root.join(".noexp/hooks.json"),
            r#"{ "preCommit": [{ "command": "exit 1" }] }"#,
        )
        .expect("modify hooks");
        let tampered = list_workspace_hooks_for_dir(&store, root, None).expect("list modified");
        assert!(
            !tampered[0].approved,
            "modifying hooks.json must invalidate approval"
        );
    });
}
