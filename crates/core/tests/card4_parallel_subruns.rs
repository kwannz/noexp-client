//! Card 4.2 (M14) integration tests:
//! - Narrow lock granularity: `browser:space:{sid}:page:{label}`, unlocked workspace reads,
//!   per-worktree workspace writes, `memory:write:{palace}`, `ssh:host:{alias}`.
//! - Resilient batch execution: panicking task yields `Err` without taking down sibling tasks.
//! - 3 parallel sub-runs each allocate their own page (`newPage`) in the shared space, execute
//!   with overlapping timestamps, close their pages on exit, and end with `owned_resources == 0`.
//! - Sub-run inherits parent `tainted_by_untrusted` and offloads oversized tool output to `StoredOutput`.

#[path = "../../../tests/support/noexp_store.rs"]
mod noexp_store;
#[path = "../../../tests/support/responses.rs"]
mod responses;

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core::guard::AskGate;
use core::run::concurrency::{
    extract_resource_lock_key_scoped, run_indexed_batch_resilient, KeyedResourceLocks,
    ResourceLockScope,
};
use core::run::{RunEngine, SubRunSpec};
use core::tools::delegate::BuiltInRole;
use core::tools::SshManager;
use drivers::SystemSshExecutor;
use kernel::{
    AppError, AppResult, BrowserAction, BrowserDriver, BrowserExecResult, BrowserSpaceState,
    BrowserSpaceStatus, EventSink, RunEvent, ToolCallRequest, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};
use net::HttpModelClient;
use tokio::net::TcpListener;
use tokio::sync::watch;

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[test]
fn m14_narrow_lock_keys_per_page_worktree_palace_and_unlocked_reads() {
    let scope = ResourceLockScope {
        conversation_id: "conv-1",
        browser_space_id: Some("sp-7"),
        browser_page_label: Some("p3"),
        workspace_write_root: Some("/tmp/wt/run-42"),
        default_palace_id: Some("palace-main"),
    };

    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "1".into(),
                name: "ego_browser_run".into(),
                arguments: r#"{"actions":[]}"#.into(),
            },
            &scope
        ),
        Some("browser:space:sp-7:page:p3".to_string())
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "2".into(),
                name: "workspace_read_file".into(),
                arguments: r#"{"path":"a.rs"}"#.into(),
            },
            &scope
        ),
        None
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "3".into(),
                name: "workspace_glob".into(),
                arguments: r#"{"pattern":"*.rs"}"#.into(),
            },
            &scope
        ),
        None
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "4".into(),
                name: "workspace_grep".into(),
                arguments: r#"{"pattern":"fn"}"#.into(),
            },
            &scope
        ),
        None
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "5".into(),
                name: "workspace_write_file".into(),
                arguments: r#"{"path":"a.rs","content":"x"}"#.into(),
            },
            &scope
        ),
        Some("workspace:worktree:/tmp/wt/run-42".to_string())
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "6".into(),
                name: "remember".into(),
                arguments: r#"{"content":"fact","palace":"palace-custom"}"#.into(),
            },
            &scope
        ),
        Some("memory:write:palace-custom".to_string())
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "7".into(),
                name: "remember".into(),
                arguments: r#"{"content":"fact"}"#.into(),
            },
            &scope
        ),
        Some("memory:write:palace-main".to_string())
    );
    assert_eq!(
        extract_resource_lock_key_scoped(
            &ToolCallRequest {
                id: "8".into(),
                name: "ssh_exec".into(),
                arguments: r#"{"profile_id":"prod-01","command":"uptime"}"#.into(),
            },
            &scope
        ),
        Some("ssh:host:prod-01".to_string())
    );
}

#[test]
fn m14_resilient_batch_isolates_panicking_worker_from_siblings() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let locks = Arc::new(KeyedResourceLocks::new());
        let items = vec![(None, "ok-0"), (None, "panic-1"), (None, "ok-2")];
        let outcomes = run_indexed_batch_resilient(
            items,
            3,
            locks,
            Some("run-resilient".to_string()),
            |_idx, label| async move {
                if label == "panic-1" {
                    panic!("simulated worker crash");
                }
                format!("done:{label}")
            },
        )
        .await;

        assert_eq!(outcomes.len(), 3);
        assert_eq!(outcomes[0].as_deref(), Ok("done:ok-0"));
        assert!(
            outcomes[1].is_err(),
            "panicking item must return Err, not crash batch"
        );
        assert_eq!(outcomes[2].as_deref(), Ok("done:ok-2"));
    });
}

struct ParallelPageTrackingBrowser {
    next_page_num: AtomicUsize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    spaces: Mutex<Vec<BrowserSpaceState>>,
    closed_pages: Mutex<Vec<(String, String)>>,
    used_pages: Mutex<Vec<(String, String)>>,
    oversized_snapshot: bool,
}

impl ParallelPageTrackingBrowser {
    fn new(oversized_snapshot: bool) -> Self {
        Self {
            next_page_num: AtomicUsize::new(1),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            spaces: Mutex::new(Vec::new()),
            closed_pages: Mutex::new(Vec::new()),
            used_pages: Mutex::new(Vec::new()),
            oversized_snapshot,
        }
    }
}

impl BrowserDriver for ParallelPageTrackingBrowser {
    fn allocate_space_with_profile<'life0, 'async_trait>(
        &'life0 self,
        conversation_id: Option<String>,
        _profile_id: Option<String>,
    ) -> BoxFut<'async_trait, AppResult<BrowserSpaceState>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.allocate_space(conversation_id)
    }

    fn is_available<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { true })
    }

    fn set_space_status<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
        _status: BrowserSpaceStatus,
    ) -> BoxFut<'async_trait, AppResult<()>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Ok(()) })
    }

    fn list_profiles<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, AppResult<Vec<kernel::BrowserProfileInfo>>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("list_profiles is outside this test")
    }

    fn hand_off_space<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
        _reason: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<kernel::BrowserHandOffInfo>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("hand_off_space is outside this test")
    }

    fn take_over_space<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<BrowserSpaceState>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("take_over_space is outside this test")
    }

    fn pick_element<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<serde_json::Value>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("pick_element is outside this test")
    }

    fn cancel_active<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("cancel_active is outside this test")
    }

    fn health_check<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("health_check is outside this test")
    }
    fn allocate_space<'life0, 'async_trait>(
        &'life0 self,
        conversation_id: Option<String>,
    ) -> BoxFut<'async_trait, Result<BrowserSpaceState, AppError>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut guard = self.spaces.lock().expect("lock");
            let st = BrowserSpaceState {
                space_id: "space-shared-1".to_string(),
                conversation_id,
                url: "about:blank".to_string(),
                title: "Shared Space".to_string(),
                status: BrowserSpaceStatus::Idle,
                last_snapshot_summary: None,
                screenshot_base64: None,
                notice: None,
                updated_at: String::new(),
            };
            guard.push(st.clone());
            Ok(st)
        })
    }

    fn release_space<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
    ) -> BoxFut<'async_trait, Result<bool, AppError>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(true) })
    }

    fn list_spaces<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, Result<Vec<BrowserSpaceState>, AppError>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(self.spaces.lock().expect("lock").clone()) })
    }

    fn allocate_page<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let num = self.next_page_num.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(format!("p{num}"))
        })
    }

    fn close_page<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        space_id: &'life1 str,
        page_label: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.closed_pages
                .lock()
                .expect("lock")
                .push((space_id.to_string(), page_label.to_string()));
            Ok(true)
        })
    }

    fn execute_compound_actions<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        space_id: &'life1 str,
        actions: &'life2 [BrowserAction],
        task_done_cleanup: bool,
    ) -> BoxFut<'async_trait, Result<BrowserExecResult, AppError>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.execute_compound_actions_on_page(space_id, None, actions, task_done_cleanup, false)
                .await
        })
    }

    fn execute_compound_actions_on_page<'life0, 'life1, 'life2, 'life3, 'async_trait>(
        &'life0 self,
        space_id: &'life1 str,
        page_label: Option<&'life2 str>,
        actions: &'life3 [BrowserAction],
        task_done_cleanup: bool,
        _capture_screenshot: bool,
    ) -> BoxFut<'async_trait, Result<BrowserExecResult, AppError>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let cur = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(cur, Ordering::SeqCst);
            let label = page_label.unwrap_or("p1").to_string();
            self.used_pages
                .lock()
                .expect("lock")
                .push((space_id.to_string(), label.clone()));

            tokio::time::sleep(Duration::from_millis(160)).await;
            self.in_flight.fetch_sub(1, Ordering::SeqCst);

            let url = actions
                .iter()
                .rev()
                .find_map(|a| match a {
                    BrowserAction::Navigate { url } => Some(url.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "https://docs.example.com".to_string());
            let snapshot = if self.oversized_snapshot {
                "X".repeat(DEFAULT_STORED_OUTPUT_INLINE_CHARS + 500)
            } else {
                format!("heading \"Loaded {url} on {label}\"")
            };
            Ok(BrowserExecResult {
                space_id: space_id.to_string(),
                url,
                title: format!("Page {label}"),
                semantic_snapshot: snapshot,
                screenshot_base64: None,
                cleaned_up: task_done_cleanup,
                step_logs: vec![format!("page={label}")],
            })
        })
    }
}

#[test]
fn m14_three_parallel_subruns_use_distinct_pages_overlap_close_pages_and_offload() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let req_counter = Arc::new(AtomicUsize::new(0));
        let offloaded_outputs = Arc::new(AtomicUsize::new(0));
        let offloaded_srv = Arc::clone(&offloaded_outputs);
        let server = responses::routed(listener, 6, move |body, _index| {
            assert_eq!(body["model"], kernel::DEFAULT_MODEL_ID);
            let tool_outputs: Vec<String> = body["input"]
                .as_array()
                .expect("Responses input")
                .iter()
                .filter(|item| item["type"] == "function_call_output")
                .map(|item| item["output"].as_str().expect("tool output text").to_string())
                .collect();
            let reply = if let Some(output) = tool_outputs.first() {
                assert!(
                    output.contains("ref_tool_") || output.contains("fetch_ref"),
                    "M14: oversized sub-run tool output must be offloaded to StoredOutput, got: {output}"
                );
                offloaded_srv.fetch_add(1, Ordering::SeqCst);
                responses::completed("resp_sub_done", responses::message("Sub-run finished with offloaded ref."))
            } else {
                let idx = req_counter.fetch_add(1, Ordering::SeqCst) + 1;
                let tool_args = serde_json::json!({
                    "actions": [{ "type": "navigate", "url": format!("https://site{idx}.example.com") }]
                })
                .to_string();
                responses::tool_call(&format!("call_sub_{idx}"), "ego_browser_run", &tool_args)
            };
            async move { reply }
        });

        let dir = tempfile::tempdir().expect("temp dir");
        let store = noexp_store::isolated_store(dir.path(), &noexp_store::noexp_config());
        let conv = store
            .create_conversation(
                Some("Parallel Browse".into()), Some(kernel::DEFAULT_MODEL_ID.into()), None,
            )
            .expect("conv");
        for idx in 1..=3 {
            store
                .grant_site_permission(&conv.id, &format!("https://site{idx}.example.com"))
                .expect("grant site");
        }

        let browser = Arc::new(ParallelPageTrackingBrowser::new(true));
        let approvals = Arc::new(AskGate::new());
        let ssh = Arc::new(SshManager::new(
            store.clone(),
            Arc::new(SystemSshExecutor::default()),
        ));
        let runner = RunEngine::new(
            Arc::new(HttpModelClient::for_loopback(addr).expect("HTTP transport")),
            store.clone(),
            browser.clone(),
            approvals,
            ssh,
        );
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        let (_tx, base_rx) = watch::channel(false);
        let make_spec = |id: &str| SubRunSpec {
            run_id: id.to_string(),
            parent_run_id: "parent-par".to_string(),
            conversation_id: conv.id.clone(),
            role: BuiltInRole::Researcher,
            custom_role: None,
            task_brief: format!("Browse for {id}"),
            model_id: kernel::DEFAULT_MODEL_ID.to_string(),
            enable_thinking: false,
            enable_browser: true,
            parent_tainted_by_untrusted: true,
            max_steps: 4,
            max_duration: Duration::from_secs(15),
            cancel_rx: base_rx.clone(),
        };

        let started = Instant::now();
        let (r1, r2, r3) = tokio::join!(
            runner.execute_sub_run(make_spec("sub-par-1"), Arc::clone(&sink)),
            runner.execute_sub_run(make_spec("sub-par-2"), Arc::clone(&sink)),
            runner.execute_sub_run(make_spec("sub-par-3"), Arc::clone(&sink)),
        );
        let elapsed = started.elapsed();

        let o1 = r1.expect("sub 1 ok");
        let o2 = r2.expect("sub 2 ok");
        let o3 = r3.expect("sub 3 ok");
        assert!(!o1.cancelled && !o2.cancelled && !o3.cancelled);

        assert!(
            browser.max_in_flight.load(Ordering::SeqCst) >= 2,
            "M14: parallel sub-runs must overlap in browser driver (max_in_flight={})",
            browser.max_in_flight.load(Ordering::SeqCst)
        );
        assert!(
            elapsed < Duration::from_millis(450),
            "M14: 3 x 160ms browser sub-runs must run concurrently, elapsed={elapsed:?}"
        );

        let mut used: Vec<String> = browser
            .used_pages
            .lock()
            .expect("lock")
            .iter()
            .map(|(_, label)| label.clone())
            .collect();
        used.sort();
        used.dedup();
        assert_eq!(used.len(), 3, "each sub-run must browse on its own page, used={used:?}");
        assert_eq!(
            offloaded_outputs.load(Ordering::SeqCst),
            3,
            "every sub-run must return its oversized browser output to the model as a stored reference"
        );

        let closed = browser.closed_pages.lock().expect("lock").clone();
        assert_eq!(closed.len(), 3, "all 3 sub-runs must close their pages");
        let mut closed_labels: Vec<String> = closed.iter().map(|(_, label)| label.clone()).collect();
        closed_labels.sort();
        assert_eq!(closed_labels, used, "each sub-run must close exactly the page it used");
        for id in ["sub-par-1", "sub-par-2", "sub-par-3"] {
            assert_eq!(runner.resources().owned_resources(id), 0);
        }

        // Verify leak-detection + forced cleanup path when a resource was leaked.
        runner
            .resources()
            .register_page("leaked-run", "space-shared-1", "p99");
        assert_eq!(runner.resources().owned_resources("leaked-run"), 1);
        let leaked_cleaned = runner
            .resources()
            .assert_and_cleanup_run_resources("leaked-run", browser.as_ref(), None)
            .await;
        assert_eq!(leaked_cleaned, 1);
        assert_eq!(runner.resources().owned_resources("leaked-run"), 0);

        server.await.expect("server join");
    });
}
