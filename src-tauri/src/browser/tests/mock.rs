use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::browser::script::{
    clean_and_truncate_snapshot, summarize_snapshot, DEFAULT_MAX_SNAPSHOT_CHARS,
    DEFAULT_SUMMARY_CHARS,
};
use crate::browser::BrowserDriver;
use crate::error::AppError;
use crate::models::{BrowserAction, BrowserExecResult, BrowserSpaceState, BrowserSpaceStatus};

// --- Deterministic MockBrowserDriver for headless unit & integration tests ---

struct MockSpace {
    state: BrowserSpaceState,
    last_activity: Instant,
    filled_values: HashMap<String, String>,
}

/// Deterministic in-memory `BrowserDriver` for headless tests and offline previews.
#[derive(Clone)]
pub struct MockBrowserDriver {
    stale_ttl: Duration,
    max_spaces: usize,
    spaces: Arc<RwLock<HashMap<String, MockSpace>>>,
    next_error: Arc<Mutex<Option<String>>>,
}

impl Default for MockBrowserDriver {
    fn default() -> Self {
        Self::new(Duration::from_secs(30 * 60), 8)
    }
}

impl MockBrowserDriver {
    pub fn new(stale_ttl: Duration, max_spaces: usize) -> Self {
        Self {
            stale_ttl,
            max_spaces: max_spaces.max(1),
            spaces: Arc::new(RwLock::new(HashMap::new())),
            next_error: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn fail_next_with(&self, message: impl Into<String>) {
        let mut guard = self.next_error.lock().await;
        *guard = Some(message.into());
    }

    pub async fn reclaim_stale_spaces(&self) -> usize {
        let now = Instant::now();
        let mut guard = self.spaces.write().await;
        let stale: Vec<String> = guard
            .iter()
            .filter(|(_, s)| {
                matches!(
                    s.state.status,
                    BrowserSpaceStatus::Idle | BrowserSpaceStatus::Closed
                ) && now.duration_since(s.last_activity) >= self.stale_ttl
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &stale {
            guard.remove(id);
        }
        stale.len()
    }

    pub async fn get_space(&self, space_id: &str) -> Option<BrowserSpaceState> {
        let guard = self.spaces.read().await;
        guard.get(space_id).map(|s| s.state.clone())
    }
}

#[async_trait]
impl BrowserDriver for MockBrowserDriver {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        self.reclaim_stale_spaces().await;
        let mut guard = self.spaces.write().await;

        if guard.len() >= self.max_spaces {
            let oldest = guard
                .iter()
                .filter(|(_, s)| {
                    matches!(
                        s.state.status,
                        BrowserSpaceStatus::Idle | BrowserSpaceStatus::Closed
                    )
                })
                .min_by_key(|(_, s)| s.last_activity)
                .map(|(id, _)| id.clone());
            if let Some(evict_id) = oldest {
                guard.remove(&evict_id);
            } else {
                return Err(AppError::Browser(format!(
                    "Maximum concurrent mock spaces ({}) reached",
                    self.max_spaces
                )));
            }
        }

        let raw_id = Uuid::new_v4().simple().to_string();
        let short_id = raw_id.get(..8).unwrap_or(&raw_id);
        let space_id = format!("mock-space-{short_id}");
        let state = BrowserSpaceState {
            space_id: space_id.clone(),
            conversation_id,
            url: "about:blank".to_string(),
            title: "Mock Space".to_string(),
            status: BrowserSpaceStatus::Idle,
            last_snapshot_summary: None,
            screenshot_base64: None,
            updated_at: Utc::now().to_rfc3339(),
        };

        guard.insert(
            space_id,
            MockSpace {
                state: state.clone(),
                last_activity: Instant::now(),
                filled_values: HashMap::new(),
            },
        );
        Ok(state)
    }

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
        let mut guard = self.spaces.write().await;
        Ok(guard.remove(space_id).is_some())
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        self.reclaim_stale_spaces().await;
        let guard = self.spaces.read().await;
        let mut list: Vec<BrowserSpaceState> = guard.values().map(|s| s.state.clone()).collect();
        list.sort_by(|a, b| a.updated_at.cmp(&b.updated_at).then(a.space_id.cmp(&b.space_id)));
        Ok(list)
    }

    async fn set_space_status(
        &self,
        space_id: &str,
        status: BrowserSpaceStatus,
    ) -> Result<(), AppError> {
        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Mock browser space {space_id} not found")))?;
        space.state.status = status;
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();
        Ok(())
    }

    async fn health_check(&self) -> Result<String, AppError> {
        Ok("mock-ego-browser ready".to_string())
    }

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        if actions.is_empty() {
            return Err(AppError::InvalidInput(
                "Browser action list cannot be empty".to_string(),
            ));
        }

        if let Some(err_msg) = self.next_error.lock().await.take() {
            return Err(AppError::Browser(err_msg));
        }

        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Mock browser space {space_id} not found")))?;

        let mut step_logs = Vec::with_capacity(actions.len() + 1);
        let mut snapshot_limit = DEFAULT_MAX_SNAPSHOT_CHARS;

        for action in actions {
            match action {
                BrowserAction::Navigate { url } => {
                    space.state.url = url.clone();
                    space.state.title = format!("Page: {url}");
                    step_logs.push(format!("navigate: {url}"));
                }
                BrowserAction::Wait { selector, ms } => match (selector, ms) {
                    (Some(sel), _) => step_logs.push(format!("wait: selector {sel}")),
                    (None, Some(delay)) => step_logs.push(format!("wait: {delay}ms")),
                    (None, None) => step_logs.push("wait: load".to_string()),
                },
                BrowserAction::Fill { selector, value } => {
                    space.filled_values.insert(selector.clone(), value.clone());
                    step_logs.push(format!("fill: {selector}"));
                }
                BrowserAction::Click { selector } => {
                    step_logs.push(format!("click: {selector}"));
                }
                BrowserAction::Snapshot { max_chars } => {
                    if let Some(limit) = max_chars {
                        snapshot_limit = (*limit).max(64);
                    }
                    step_logs.push("snapshot: captured".to_string());
                }
            }
        }

        let mut raw_snapshot = format!(
            "document [url={}] [title={}]\n  main\n    heading \"{}\"",
            space.state.url, space.state.title, space.state.title
        );
        if !space.filled_values.is_empty() {
            let mut entries: Vec<(&String, &String)> = space.filled_values.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            for (sel, val) in entries {
                raw_snapshot.push_str(&format!("\n    textbox \"{sel}\" value=\"{val}\""));
            }
        }

        let semantic_snapshot = clean_and_truncate_snapshot(&raw_snapshot, snapshot_limit);
        let fake_screenshot = Some("bW9jay1wbmc=".to_string());

        space.state.status = BrowserSpaceStatus::Idle;
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();

        if task_done_cleanup {
            space.state.last_snapshot_summary = None;
            space.state.screenshot_base64 = None;
            step_logs.push("cleanup: burn-after-reading snapshot state cleared".to_string());
        } else {
            space.state.last_snapshot_summary =
                Some(summarize_snapshot(&semantic_snapshot, DEFAULT_SUMMARY_CHARS));
            space.state.screenshot_base64 = fake_screenshot.clone();
        }

        Ok(BrowserExecResult {
            space_id: space_id.to_string(),
            url: space.state.url.clone(),
            title: space.state.title.clone(),
            semantic_snapshot,
            screenshot_base64: fake_screenshot,
            cleaned_up: task_done_cleanup,
            step_logs,
        })
    }
}

