//! Card 4.1 (M14) end-to-end integration test:
//! - Conversation persists `browser_space_id` across replies.
//! - Root run completion NEVER closes the browsing space.
//! - Closing occurs ONLY on explicit `finish_space`, user `release_browser_space`, or `delete_conversation`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use app::AppContext;
use drivers::SystemSshExecutor;
use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserDriver, BrowserExecResult,
    BrowserSpaceState, BrowserSpaceStatus, EventSink, GlobalConfig, RunEvent, SendMessageRequest,
    SshDriver, Store,
};
use net::HttpModelClient;
use store::SqliteStore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
}

fn sse_resp(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

async fn read_req(stream: &mut tokio::net::TcpStream) {
    let mut buf = vec![0u8; 32 * 1024];
    let _ = stream.read(&mut buf).await;
}

#[test]
fn m14_space_persists_across_replies_and_closes_only_on_explicit_finish_or_delete() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            // Reply 1 Turn 1: navigate (no screenshot by default)
            let (mut s1, _) = listener.accept().await.expect("a1");
            read_req(&mut s1).await;
            let sse1 = concat!(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_p1\",\"type\":\"function\",\"function\":{\"name\":\"ego_browser_run\",\"arguments\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"navigate\\\",\\\"url\\\":\\\"https://docs.example.com/p1\\\"}]}\"}}]}}]}\n\n",
                "data: [DONE]\n\n"
            );
            s1.write_all(sse_resp(sse1).as_bytes()).await.expect("w1");

            // Reply 1 Turn 2: final answer
            let (mut s2, _) = listener.accept().await.expect("a2");
            read_req(&mut s2).await;
            let sse2 = "data: {\"choices\":[{\"delta\":{\"content\":\"Opened page 1.\"}}]}\n\ndata: [DONE]\n\n";
            s2.write_all(sse_resp(sse2).as_bytes()).await.expect("w2");

            // Reply 2 Turn 1: navigate again WITHOUT specifying space_id -> MUST reuse space-persist-1
            let (mut s3, _) = listener.accept().await.expect("a3");
            read_req(&mut s3).await;
            let sse3 = concat!(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_p2\",\"type\":\"function\",\"function\":{\"name\":\"ego_browser_run\",\"arguments\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"navigate\\\",\\\"url\\\":\\\"https://docs.example.com/p2\\\"}],\\\"capture_screenshot\\\":true}\"}}]}}]}\n\n",
                "data: [DONE]\n\n"
            );
            s3.write_all(sse_resp(sse3).as_bytes()).await.expect("w3");

            // Reply 2 Turn 2: final answer
            let (mut s4, _) = listener.accept().await.expect("a4");
            read_req(&mut s4).await;
            let sse4 = "data: {\"choices\":[{\"delta\":{\"content\":\"Opened page 2.\"}}]}\n\ndata: [DONE]\n\n";
            s4.write_all(sse_resp(sse4).as_bytes()).await.expect("w4");

            // Reply 3 Turn 1: explicit finish_space
            let (mut s5, _) = listener.accept().await.expect("a5");
            read_req(&mut s5).await;
            let sse5 = concat!(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_fin\",\"type\":\"function\",\"function\":{\"name\":\"ego_browser_run\",\"arguments\":\"{\\\"actions\\\":[],\\\"finish_space\\\":true}\"}}]}}]}\n\n",
                "data: [DONE]\n\n"
            );
            s5.write_all(sse_resp(sse5).as_bytes()).await.expect("w5");

            // Reply 3 Turn 2: final answer
            let (mut s6, _) = listener.accept().await.expect("a6");
            read_req(&mut s6).await;
            let sse6 = "data: {\"choices\":[{\"delta\":{\"content\":\"Closed browsing space.\"}}]}\n\ndata: [DONE]\n\n";
            s6.write_all(sse_resp(sse6).as_bytes()).await.expect("w6");
        });

        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("db"));
        store
            .save_config(&GlobalConfig {
                gateway_base_url: format!("http://{addr}/v1"),
                api_key: "sk-test".to_string(),
                default_model: "gpt-4.1".to_string(),
                ..Default::default()
            })
            .expect("cfg");
        let browser = Arc::new(RecordingBrowserDriver::new());
        let ssh: Arc<dyn SshDriver> = Arc::new(SystemSshExecutor::default());
        let ctx = AppContext::with_ports(
            Arc::clone(&store),
            Arc::new(HttpModelClient::production().expect("HTTP transport")),
            browser.clone(),
            ssh,
        );

        let conv = ctx
            .create_conversation(Some("Persistent Space".to_string()), Some("gpt-4.1".to_string()), None)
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
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .expect("prep1");
        ctx.runner.execute_run(p1, Arc::clone(&sink)).await.expect("run1");

        // Root run normal end MUST NOT close space; browser_space_id is persisted on conversation!
        assert!(browser.finish_calls.lock().expect("lock").is_empty());
        let conv_after_1 = store.get_conversation(&conv.id).expect("conv1");
        assert_eq!(conv_after_1.browser_space_id.as_deref(), Some("space-persist-1"));
        assert_eq!(conv_after_1.browser_control_state, BrowserControlState::Agent);

        // Reply 2: reuses the exact same space_id across replies and honors explicit capture_screenshot
        let (_, p2) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Now visit page 2 with screenshot".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .expect("prep2");
        ctx.runner.execute_run(p2, Arc::clone(&sink)).await.expect("run2");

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
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .expect("prep3");
        ctx.runner.execute_run(p3, Arc::clone(&sink)).await.expect("run3");

        assert_eq!(
            browser.finish_calls.lock().expect("lock").as_slice(),
            &["space-persist-1".to_string()]
        );
        let conv_after_3 = store.get_conversation(&conv.id).expect("conv3");
        assert_eq!(conv_after_3.browser_space_id, None);
        assert_eq!(conv_after_3.browser_control_state, BrowserControlState::Idle);

        // Also verify user release_browser_space & delete_conversation clear/close spaces
        let sp2 = ctx
            .allocate_browser_space_with_profile(Some(conv.id.clone()), None, sink.as_ref())
            .await
            .expect("alloc sp2");
        assert_eq!(
            store.get_conversation(&conv.id).expect("conv").browser_space_id.as_deref(),
            Some(sp2.space_id.as_str())
        );
        assert!(ctx.release_browser_space(&sp2.space_id).await.expect("release"));
        assert_eq!(store.get_conversation(&conv.id).expect("conv").browser_space_id, None);

        let sp3 = ctx
            .allocate_browser_space_with_profile(Some(conv.id.clone()), None, sink.as_ref())
            .await
            .expect("alloc sp3");
        assert!(ctx.delete_conversation(&conv.id).await.expect("delete conv"));
        assert!(
            browser
                .release_calls
                .lock()
                .expect("lock")
                .contains(&sp3.space_id),
            "delete_conversation must close conversation browsing space"
        );

        server.await.expect("server join");
    });
}
