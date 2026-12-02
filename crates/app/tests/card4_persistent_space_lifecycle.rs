//! Card 4.1 (M14) end-to-end integration test:
//! - Conversation persists `browser_space_id` across replies.
//! - Root run completion NEVER closes the browsing space.
//! - Closing occurs ONLY on explicit `finish_space`, user `release_browser_space`, or `delete_conversation`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserDriver, BrowserExecResult,
    BrowserSpaceState, BrowserSpaceStatus, EventSink, RunEvent, SendMessageRequest,
    DEFAULT_MODEL_ID,
};
use serde_json::json;
use tokio::net::TcpListener;

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct RecordingBrowserDriver {
    spaces: Mutex<Vec<BrowserSpaceState>>,
    exec_calls: Mutex<Vec<(String, Option<String>, bool)>>,
    finish_calls: Mutex<Vec<String>>,
    release_calls: Mutex<Vec<String>>,
}

impl RecordingBrowserDriver {
    fn new() -> Self {
        Self {
            spaces: Mutex::new(Vec::new()),
            exec_calls: Mutex::new(Vec::new()),
            finish_calls: Mutex::new(Vec::new()),
            release_calls: Mutex::new(Vec::new()),
        }
    }
}

impl BrowserDriver for RecordingBrowserDriver {
    fn allocate_space<'life0, 'async_trait>(
        &'life0 self,
        conversation_id: Option<String>,
    ) -> BoxFut<'async_trait, Result<BrowserSpaceState, AppError>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut guard = self.spaces.lock().expect("lock spaces");
            let idx = guard.len() + 1;
            let state = BrowserSpaceState {
                space_id: format!("space-persist-{idx}"),
                conversation_id,
                url: "about:blank".to_string(),
                title: "Persistent Space".to_string(),
                status: BrowserSpaceStatus::Idle,
                last_snapshot_summary: None,
                screenshot_base64: None,
                notice: None,
                updated_at: String::new(),
            };
            guard.push(state.clone());
            Ok(state)
        })
    }

    fn release_space<'life0, 'life1, 'async_trait>(
        &'life0 self,
        space_id: &'life1 str,
    ) -> BoxFut<'async_trait, Result<bool, AppError>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.release_calls
                .lock()
                .expect("lock")
                .push(space_id.to_string());
            let mut guard = self.spaces.lock().expect("lock spaces");
            let before = guard.len();
            guard.retain(|s| s.space_id != space_id);
            Ok(guard.len() < before)
        })
    }

    fn finish_space<'life0, 'life1, 'async_trait>(
        &'life0 self,
        space_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.finish_calls
                .lock()
                .expect("lock")
                .push(space_id.to_string());
            self.release_space(space_id).await
        })
    }

    fn list_spaces<'life0, 'async_trait>(
        &'life0 self,
    ) -> BoxFut<'async_trait, Result<Vec<BrowserSpaceState>, AppError>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(self.spaces.lock().expect("lock spaces").clone()) })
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
        capture_screenshot: bool,
    ) -> BoxFut<'async_trait, Result<BrowserExecResult, AppError>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        'life3: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.exec_calls.lock().expect("lock").push((
                space_id.to_string(),
                page_label.map(ToString::to_string),
                capture_screenshot,
            ));
            let url = actions
                .iter()
                .rev()
                .find_map(|a| match a {
                    BrowserAction::Navigate { url } => Some(url.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "https://docs.example.com".to_string());
            Ok(BrowserExecResult {
                space_id: space_id.to_string(),
                url: url.clone(),
                title: "Docs".to_string(),
                semantic_snapshot: format!("heading \"Loaded {url}\""),
                screenshot_base64: if capture_screenshot {
                    Some("c2hvdA==".to_string())
                } else {
                    None
                },
                cleaned_up: task_done_cleanup,
                step_logs: vec![format!("navigate: {url}")],
            })
        })
    }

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

    fn allocate_page<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
    ) -> BoxFut<'async_trait, AppResult<String>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("allocate_page is outside this test")
    }

    fn close_page<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _space_id: &'life1 str,
        _page_label: &'life2 str,
    ) -> BoxFut<'async_trait, AppResult<bool>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        unreachable!("close_page is outside this test")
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
}

#[test]
fn m14_space_persists_across_replies_and_closes_only_on_explicit_finish_or_delete() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let browse = |call_id: &str, args: serde_json::Value| {
            responses::tool_call(call_id, "ego_browser_run", &args.to_string())
        };
        let replies = vec![
            // Reply 1 Turn 1: navigate (no screenshot by default)
            browse(
                "call_p1",
                json!({"actions":[{"type":"navigate","url":"https://docs.example.com/p1"}]}),
            ),
            // Reply 1 Turn 2: final answer
            responses::streamed("resp_p1_done", "", &["Opened page 1."], None),
            // Reply 2 Turn 1: navigate again WITHOUT specifying space_id -> MUST reuse space-persist-1
            browse(
                "call_p2",
                json!({"actions":[{"type":"navigate","url":"https://docs.example.com/p2"}],
                "capture_screenshot":true}),
            ),
            // Reply 2 Turn 2: final answer
            responses::streamed("resp_p2_done", "", &["Opened page 2."], None),
            // Reply 3 Turn 1: explicit finish_space
            browse("call_fin", json!({"actions":[],"finish_space":true})),
            // Reply 3 Turn 2: final answer
            responses::streamed("resp_fin_done", "", &["Closed browsing space."], None),
        ];
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (requests, server) = responses::scripted(listener, replies);

        // The shared NOEXP fixture (real SQLite file, real HTTP client on the loopback Responses
        // gateway, isolated SSH); only the browser port records calls so the space lifecycle can
        // be observed.
        let dir = tempfile::tempdir().expect("tempdir");
        let browser = Arc::new(RecordingBrowserDriver::new());
        let ports = support::Ports {
            browser: Some(browser.clone()),
            ..support::Ports::default()
        };
        let ctx = support::configure(
            support::open_with(dir.path(), addr, ports),
            "temporary-test-value",
        );
        let store = Arc::clone(&ctx.store);

        let conv = ctx
            .create_conversation(
                Some("Persistent Space".to_string()),
                Some(DEFAULT_MODEL_ID.to_string()),
                None,
            )
            .expect("conv");
        store
            .grant_site_permission(&conv.id, "https://docs.example.com")
            .expect("grant");
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // Reply 1
        let (_, p1) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Visit page 1".to_string(),
                model: Some(DEFAULT_MODEL_ID.to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            })
            .expect("prep1");
        ctx.runner
            .execute_run(p1, Arc::clone(&sink))
            .await
            .expect("run1");

        // Root run normal end MUST NOT close space; browser_space_id is persisted on conversation!
        assert!(browser.finish_calls.lock().expect("lock").is_empty());
        let conv_after_1 = store.get_conversation(&conv.id).expect("conv1");
        assert_eq!(
            conv_after_1.browser_space_id.as_deref(),
            Some("space-persist-1")
        );
        assert_eq!(
            conv_after_1.browser_control_state,
            BrowserControlState::Agent
        );

        // Reply 2: reuses the exact same space_id across replies and honors explicit capture_screenshot
        let (_, p2) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Now visit page 2 with screenshot".to_string(),
                model: Some(DEFAULT_MODEL_ID.to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            })
            .expect("prep2");
        ctx.runner
            .execute_run(p2, Arc::clone(&sink))
            .await
            .expect("run2");

        assert!(browser.finish_calls.lock().expect("lock").is_empty());
        let execs = browser.exec_calls.lock().expect("lock").clone();
        assert_eq!(execs.len(), 2);
        assert_eq!(execs[0], ("space-persist-1".to_string(), None, false));
        assert_eq!(execs[1], ("space-persist-1".to_string(), None, true));

        // Reply 3: explicit finish_space closes it and clears browser_space_id
        let (_, p3) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "We are done browsing".to_string(),
                model: Some(DEFAULT_MODEL_ID.to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            })
            .expect("prep3");
        ctx.runner
            .execute_run(p3, Arc::clone(&sink))
            .await
            .expect("run3");

        assert_eq!(
            browser.finish_calls.lock().expect("lock").as_slice(),
            &["space-persist-1".to_string()]
        );
        let conv_after_3 = store.get_conversation(&conv.id).expect("conv3");
        assert_eq!(conv_after_3.browser_space_id, None);
        assert_eq!(
            conv_after_3.browser_control_state,
            BrowserControlState::Idle
        );

        // Also verify user release_browser_space & delete_conversation clear/close spaces
        let sp2 = ctx
            .allocate_browser_space_with_profile(Some(conv.id.clone()), None, sink.as_ref())
            .await
            .expect("alloc sp2");
        assert_eq!(
            store
                .get_conversation(&conv.id)
                .expect("conv")
                .browser_space_id
                .as_deref(),
            Some(sp2.space_id.as_str())
        );
        assert!(ctx
            .release_browser_space(&sp2.space_id)
            .await
            .expect("release"));
        assert_eq!(
            store
                .get_conversation(&conv.id)
                .expect("conv")
                .browser_space_id,
            None
        );

        let sp3 = ctx
            .allocate_browser_space_with_profile(Some(conv.id.clone()), None, sink.as_ref())
            .await
            .expect("alloc sp3");
        assert!(ctx
            .delete_conversation(&conv.id)
            .await
            .expect("delete conv"));
        assert!(
            browser
                .release_calls
                .lock()
                .expect("lock")
                .contains(&sp3.space_id),
            "delete_conversation must close conversation browsing space"
        );

        server.await.expect("server join");
        let requests = requests.lock().expect("captured requests").clone();
        assert_eq!(
            requests.len(),
            6,
            "three replies of two Responses turns each"
        );
        for (index, call_id) in [(1, "call_p1"), (3, "call_p2"), (5, "call_fin")] {
            assert!(
                requests[index]["input"]
                    .as_array()
                    .expect("Responses input")
                    .iter()
                    .any(|i| i["type"] == "function_call_output" && i["call_id"] == call_id),
                "turn {index} must return the browser result for {call_id}"
            );
        }
    });
}
