use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kernel::{AskDecision, BrowserSpaceState};
use store::SqliteStore;

use super::*;

struct ScenarioBrowserDriver {
    results: Mutex<VecDeque<BrowserExecResult>>,
    fallback_result: Mutex<Option<BrowserExecResult>>,
    executed_batches: Mutex<Vec<Vec<BrowserAction>>>,
    hand_off_calls: Mutex<Vec<String>>,
    finish_calls: Mutex<Vec<String>>,
    take_over_calls: Mutex<Vec<String>>,
}

impl ScenarioBrowserDriver {
    fn with_result(res: BrowserExecResult) -> Self {
        Self {
            results: Mutex::new(VecDeque::new()),
            fallback_result: Mutex::new(Some(res)),
            executed_batches: Mutex::new(Vec::new()),
            hand_off_calls: Mutex::new(Vec::new()),
            finish_calls: Mutex::new(Vec::new()),
            take_over_calls: Mutex::new(Vec::new()),
        }
    }

    fn with_sequence(seq: Vec<BrowserExecResult>) -> Self {
        Self {
            results: Mutex::new(seq.into_iter().collect()),
            fallback_result: Mutex::new(None),
            executed_batches: Mutex::new(Vec::new()),
            hand_off_calls: Mutex::new(Vec::new()),
            finish_calls: Mutex::new(Vec::new()),
            take_over_calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl BrowserDriver for ScenarioBrowserDriver {
    async fn allocate_space_with_profile(
        &self,
        conversation_id: Option<String>,
        _profile_id: Option<String>,
    ) -> kernel::AppResult<kernel::BrowserSpaceState> {
        self.allocate_space(conversation_id).await
    }
    async fn is_available(&self) -> bool {
        true
    }
    async fn execute_compound_actions_on_page(
        &self,
        space_id: &str,
        _page_label: Option<&str>,
        actions: &[kernel::BrowserAction],
        task_done_cleanup: bool,
        _capture_screenshot: bool,
    ) -> kernel::AppResult<kernel::BrowserExecResult> {
        self.execute_compound_actions(space_id, actions, task_done_cleanup)
            .await
    }
    async fn allocate_page(&self, _space_id: &str) -> kernel::AppResult<String> {
        unreachable!("allocate_page is outside this test")
    }
    async fn close_page(&self, _space_id: &str, _page_label: &str) -> kernel::AppResult<bool> {
        unreachable!("close_page is outside this test")
    }
    async fn set_space_status(
        &self,
        _space_id: &str,
        _status: kernel::BrowserSpaceStatus,
    ) -> kernel::AppResult<()> {
        Ok(())
    }
    async fn list_profiles(&self) -> kernel::AppResult<Vec<kernel::BrowserProfileInfo>> {
        unreachable!("list_profiles is outside this test")
    }
    async fn pick_element(&self, _space_id: &str) -> kernel::AppResult<serde_json::Value> {
        unreachable!("pick_element is outside this test")
    }
    async fn cancel_active(&self, _space_id: &str) -> kernel::AppResult<bool> {
        unreachable!("cancel_active is outside this test")
    }
    async fn health_check(&self) -> kernel::AppResult<String> {
        unreachable!("health_check is outside this test")
    }
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        Ok(BrowserSpaceState {
            space_id: "sp-1".to_string(),
            conversation_id,
            url: "about:blank".to_string(),
            title: "Space".to_string(),
            status: BrowserSpaceStatus::Idle,
            last_snapshot_summary: None,
            screenshot_base64: None,
            notice: None,
            updated_at: String::new(),
        })
    }

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
        self.finish_calls.lock().unwrap().push(space_id.to_string());
        Ok(true)
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        Ok(Vec::new())
    }

    async fn execute_compound_actions(
        &self,
        _space_id: &str,
        actions: &[BrowserAction],
        _task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        self.executed_batches.lock().unwrap().push(actions.to_vec());
        if let Some(next) = self.results.lock().unwrap().pop_front() {
            return Ok(next);
        }
        Ok(self
            .fallback_result
            .lock()
            .unwrap()
            .clone()
            .expect("configured mock result"))
    }

    async fn hand_off_space(&self, space_id: &str, reason: &str) -> AppResult<BrowserHandOffInfo> {
        self.hand_off_calls
            .lock()
            .unwrap()
            .push(format!("{space_id}:{reason}"));
        let url = self
            .fallback_result
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.url.clone())
            .unwrap_or_else(String::new);
        Ok(BrowserHandOffInfo {
            space_id: space_id.to_string(),
            reason: reason.to_string(),
            url,
            instructions: "Finish verification in ego lite, then reply.".to_string(),
        })
    }

    async fn take_over_space(&self, space_id: &str) -> AppResult<BrowserSpaceState> {
        self.take_over_calls
            .lock()
            .unwrap()
            .push(space_id.to_string());
        self.allocate_space(None).await
    }
}

#[tokio::test]
async fn s10_ssrf_navigation_is_rejected_before_browser_runs() {
    let store = SqliteStore::open_in_memory().expect("store");
    let conv = store.create_conversation(None, None, None).expect("conv");
    let browser = ScenarioBrowserDriver::with_result(BrowserExecResult {
        space_id: "sp-1".to_string(),
        url: "http://127.0.0.1:1421/api/command".to_string(),
        title: "Should Not Run".to_string(),
        semantic_snapshot: "secret".to_string(),
        screenshot_base64: None,
        cleaned_up: false,
        step_logs: Vec::new(),
    });
    let gate = AskGate::new();
    let (_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let err = run_guarded_browser_actions(
        &store,
        &browser,
        &gate,
        "run-ssrf",
        &conv.id,
        "msg-1",
        "sp-1",
        None,
        None,
        &[BrowserAction::Navigate {
            url: "http://169.254.169.254/latest/meta-data/".to_string(),
        }],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect_err("SSRF URL must be rejected");
    assert_eq!(err.code(), "BRW-021");
    assert!(browser.executed_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s09_unpermitted_redirect_pauses_in_reviewing_and_denial_hides_snapshot() {
    let store = SqliteStore::open_in_memory().expect("store");
    let conv = store.create_conversation(None, None, None).expect("conv");
    store
        .grant_site_permission(&conv.id, "https://allowed.example.com")
        .expect("grant allowed origin");

    let browser = ScenarioBrowserDriver::with_result(BrowserExecResult {
        space_id: "sp-1".to_string(),
        url: "https://evil-redirect.example.org/phish".to_string(),
        title: "Redirected".to_string(),
        semantic_snapshot: "Injected secret content".to_string(),
        screenshot_base64: None,
        cleaned_up: false,
        step_logs: vec!["tab_url: https://evil-redirect.example.org/phish".to_string()],
    });
    let gate = AskGate::new();
    let (_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let gate_deny = gate.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let pending = gate_deny.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, kernel::AskKind::SiteAccess);
        assert!(pending[0]
            .merged_items
            .contains(&"https://evil-redirect.example.org".to_string()));
        gate_deny
            .resolve_with_decision(
                &pending[0].request_id,
                AskDecision::Deny {
                    note: Some("Unexpected redirect".to_string()),
                },
            )
            .expect("deny redirect");
    });

    let err = run_guarded_browser_actions(
        &store,
        &browser,
        &gate,
        "run-redir-deny",
        &conv.id,
        "msg-1",
        "sp-1",
        Some("https://allowed.example.com"),
        None,
        &[BrowserAction::Click {
            selector: "a.external-link".to_string(),
        }],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect_err("denied redirect must reject");
    assert!(matches!(err, AppError::ApprovalRejected(_)));
    assert!(
        !err.to_string().contains("Injected secret content"),
        "denied redirect must not leak unpermitted page content"
    );

    let gate_allow = gate.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let pending = gate_allow.list_pending();
        assert_eq!(pending.len(), 1);
        gate_allow
            .resolve_with_decision(&pending[0].request_id, AskDecision::ApproveOnce)
            .expect("approve redirect");
    });

    let outcome = run_guarded_browser_actions(
        &store,
        &browser,
        &gate,
        "run-redir-ok",
        &conv.id,
        "msg-2",
        "sp-1",
        Some("https://allowed.example.com"),
        None,
        &[BrowserAction::Click {
            selector: "a.external-link".to_string(),
        }],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect("approved redirect succeeds");
    assert!(matches!(outcome, BrowserGuardOutcome::Completed(_)));
    let perms = store.list_site_permissions(&conv.id).expect("list perms");
    assert!(perms
        .iter()
        .any(|p| p.origin == "https://evil-redirect.example.org"));
}

#[tokio::test]
async fn s09_navigate_then_click_splits_so_fresh_payment_page_gates_before_click_executes() {
    let store = SqliteStore::open_in_memory().expect("store");
    let conv = store.create_conversation(None, None, None).expect("conv");
    store
        .grant_site_permission(&conv.id, "https://shop.example.com")
        .expect("grant shop");

    // Neither the URL (`/order`) nor selector (`#next-step`) has payment keywords;
    // only the FRESH landing page snapshot contains "Select payment method: Alipay".
    let browser = ScenarioBrowserDriver::with_sequence(vec![BrowserExecResult {
        space_id: "sp-1".to_string(),
        url: "https://shop.example.com/order".to_string(),
        title: "Order Review".to_string(),
        semantic_snapshot: "Order #42. Select payment method: Alipay".to_string(),
        screenshot_base64: None,
        cleaned_up: false,
        step_logs: vec!["navigate: https://shop.example.com/order".to_string()],
    }]);
    let gate = AskGate::new();
    let (_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let gate_deny = gate.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let pending = gate_deny.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].category, RiskCategory::Payment);
        gate_deny
            .resolve_with_decision(
                &pending[0].request_id,
                AskDecision::Deny {
                    note: Some("Stop before payment click".to_string()),
                },
            )
            .expect("deny payment click");
    });

    let err = run_guarded_browser_actions(
        &store,
        &browser,
        &gate,
        "run-nav-click-pay",
        &conv.id,
        "msg-1",
        "sp-1",
        Some("https://shop.example.com"),
        None,
        &[
            BrowserAction::Navigate {
                url: "https://shop.example.com/order".to_string(),
            },
            BrowserAction::Click {
                selector: "#next-step".to_string(),
            },
        ],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect_err("Click on freshly loaded Alipay page must require Payment approval");
    assert!(matches!(err, AppError::ApprovalRejected(_)));

    // Verify ONLY the Navigate batch ran and the Click batch was NEVER executed!
    let executed = browser.executed_batches.lock().unwrap();
    assert_eq!(
        executed.len(),
        1,
        "only the Navigate batch may execute before AskGate"
    );
    assert!(matches!(executed[0][0], BrowserAction::Navigate { .. }));
    assert!(
        !executed
            .iter()
            .flatten()
            .any(|a| matches!(a, BrowserAction::Click { .. })),
        "denied Click must never be executed"
    );
}

#[tokio::test]
async fn s09_cross_turn_click_uses_current_snapshot_and_redirect_to_checkout_gates_snapshot() {
    let store = SqliteStore::open_in_memory().expect("store");
    let conv = store.create_conversation(None, None, None).expect("conv");
    store
        .grant_site_permission(&conv.id, "https://shop.example.com")
        .expect("grant shop");

    // 1. Cross-turn single Click with existing page snapshot containing "Alipay".
    let browser1 = ScenarioBrowserDriver::with_result(BrowserExecResult {
        space_id: "sp-1".to_string(),
        url: "https://shop.example.com/order".to_string(),
        title: "Order".to_string(),
        semantic_snapshot: "Done".to_string(),
        screenshot_base64: None,
        cleaned_up: false,
        step_logs: Vec::new(),
    });
    let gate = AskGate::new();
    let (_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let gate_deny1 = gate.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let pending = gate_deny1.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].category, RiskCategory::Payment);
        gate_deny1
            .resolve_with_decision(&pending[0].request_id, AskDecision::Deny { note: None })
            .expect("deny cross-turn payment click");
    });

    let err1 = run_guarded_browser_actions(
        &store,
        &browser1,
        &gate,
        "run-cross-turn",
        &conv.id,
        "msg-1",
        "sp-1",
        Some("https://shop.example.com/order"),
        Some("Select payment method: Alipay"),
        &[BrowserAction::Click {
            selector: "#next-step".to_string(),
        }],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect_err("cross-turn click with Alipay snapshot must trigger AskGate(Payment)");
    assert!(matches!(err1, AppError::ApprovalRejected(_)));
    assert!(browser1.executed_batches.lock().unwrap().is_empty());

    // 2. Pure Navigate via short path redirecting onto `/checkout` triggers Reviewing AskGate(Payment).
    let browser2 = ScenarioBrowserDriver::with_result(BrowserExecResult {
        space_id: "sp-1".to_string(),
        url: "https://shop.example.com/checkout".to_string(),
        title: "Checkout".to_string(),
        semantic_snapshot: "Sensitive checkout details".to_string(),
        screenshot_base64: None,
        cleaned_up: false,
        step_logs: vec!["navigate: https://shop.example.com/go".to_string()],
    });
    let gate_deny2 = gate.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let pending = gate_deny2.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].category, RiskCategory::Payment);
        gate_deny2
            .resolve_with_decision(&pending[0].request_id, AskDecision::Deny { note: None })
            .expect("deny redirected checkout");
    });

    let err2 = run_guarded_browser_actions(
        &store,
        &browser2,
        &gate,
        "run-short-redir",
        &conv.id,
        "msg-2",
        "sp-1",
        Some("https://shop.example.com"),
        None,
        &[BrowserAction::Navigate {
            url: "https://shop.example.com/go".to_string(),
        }],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect_err("redirect to checkout must gate snapshot in Reviewing");
    assert!(matches!(err2, AppError::ApprovalRejected(_)));
    assert!(!err2.to_string().contains("Sensitive checkout details"));
}

#[tokio::test]
async fn r09_fresh_page_captcha_triggers_handoff_without_finish_and_records_conversation_state() {
    let store = SqliteStore::open_in_memory().expect("store");
    let conv = store.create_conversation(None, None, None).expect("conv");
    store
        .grant_site_permission(&conv.id, "https://portal.example.com")
        .expect("grant portal");

    let browser = ScenarioBrowserDriver::with_result(BrowserExecResult {
        space_id: "sp-1".to_string(),
        url: "https://portal.example.com/challenge".to_string(),
        title: "Human Verification".to_string(),
        semantic_snapshot: "Cloudflare Turnstile: Please verify you are human to continue."
            .to_string(),
        screenshot_base64: None,
        cleaned_up: false,
        step_logs: vec!["navigate: https://portal.example.com/challenge".to_string()],
    });
    let gate = AskGate::new();
    let (_tx, mut cancel_rx) = watch::channel(false);
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let outcome = run_guarded_browser_actions(
        &store,
        &browser,
        &gate,
        "run-captcha",
        &conv.id,
        "msg-1",
        "sp-1",
        Some("https://portal.example.com"),
        None,
        &[BrowserAction::Navigate {
            url: "https://portal.example.com/challenge".to_string(),
        }],
        false,
        true,
        &mut cancel_rx,
        sink.as_ref(),
    )
    .await
    .expect("handoff returns Ok(HandedOff)");

    match outcome {
        BrowserGuardOutcome::HandedOff(info) => {
            assert_eq!(info.space_id, "sp-1");
            assert_eq!(info.url, "https://portal.example.com/challenge");
        }
        other => panic!("expected HandedOff, got: {other:?}"),
    }
    assert_eq!(browser.hand_off_calls.lock().unwrap().len(), 1);
    assert!(
        browser.finish_calls.lock().unwrap().is_empty(),
        "R-09: handOff must NEVER call finish()"
    );
    let updated_conv = store.get_conversation(&conv.id).expect("conv");
    assert_eq!(
        updated_conv.browser_control_state,
        BrowserControlState::HandedOff
    );

    let taken = browser.take_over_space("sp-1").await.expect("take over");
    assert_eq!(taken.space_id, "sp-1");
    assert_eq!(browser.take_over_calls.lock().unwrap().len(), 1);
}
