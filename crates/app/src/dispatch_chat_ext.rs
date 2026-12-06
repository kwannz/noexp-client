//! 职责：多机器人群聊（Group Chat）、多模型并发对比（Prompt Fanout）与会话消息队列分发。
//! 边界与依赖：归属 `crates/app`，协调 `store::SqliteStore`、`RoutedMemoryStore`、`BackgroundTaskTracker` 与 `PiRuntime`。
//! 核心不变量/约束：群聊严禁与单助手消息队列混用；群聊保存失败必回滚本次新建的专属记忆宫殿；Fanout 后台任务进度实时同步至 `BackgroundTaskTracker`。

use std::sync::Arc;

use core::tools::routed_task_id::RoutedTaskId;
use kernel::{
    AppError, AppResult, Attachment, EventSink, FanoutSessionView, GroupBot, MemoryBackendKind,
    MessageQueueSnapshot, PalaceConfig, QueuedMessage, RunEvent,
};

use crate::background_tracker::BackgroundTaskTracker;
use crate::wiring::AppContext;

struct FanoutTrackedSink {
    tracker: Arc<BackgroundTaskTracker>,
    inner: Arc<dyn EventSink>,
}

impl EventSink for FanoutTrackedSink {
    fn emit(&self, event: RunEvent) {
        if let RunEvent::BackgroundTaskUpdated(ref info) = event {
            if matches!(
                RoutedTaskId::parse(&info.task_id),
                Some(RoutedTaskId::Fanout(_))
            ) {
                self.tracker.record_external_task(info.clone());
            }
        }
        self.inner.emit(event);
    }
}

impl AppContext {
    pub async fn save_group_bots(
        &self,
        conversation_id: &str,
        mut bots: Vec<GroupBot>,
    ) -> AppResult<Vec<GroupBot>> {
        for bot in &bots {
            self.store.require_offered_model(&bot.model_id)?;
            let meta = bot.profile_meta();
            if let Some(role) = meta.role.as_deref().filter(|r| !r.trim().is_empty()) {
                core::orchestrate::roles::resolve_agent_role(self.store.as_ref(), role)?;
            }
            if let Some(palace) = bot.palace_id.as_deref().filter(|id| !id.trim().is_empty()) {
                self.store.get_palace(palace.trim())?;
            }
        }
        let mut created = Vec::new();
        for bot in &mut bots {
            if bot
                .palace_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
            {
                continue;
            }
            match self.memory.save_palace(&PalaceConfig {
                id: String::new(),
                name: format!("{} · {}", bot.name.trim(), bot.model_id.trim()),
                backend: MemoryBackendKind::EmbeddedSqlite,
                external_url: None,
                external_api_key: None,
                has_external_api_key: false,
                chunk_size: 512,
                chunk_overlap: 64,
                updated_at: String::new(),
            }) {
                Ok(palace) => {
                    created.push(palace.id.clone());
                    bot.palace_id = Some(palace.id);
                }
                Err(err) => {
                    self.discard_palaces(&created);
                    return Err(err);
                }
            }
        }
        let previous_palace_ids: Vec<String> = match self.store.list_group_bots(conversation_id) {
            Ok(existing) => existing.into_iter().filter_map(|b| b.palace_id).collect(),
            Err(err) => {
                tracing::warn!(conversation_id = %conversation_id, error = %err, "failed to list previous group bots before save");
                Vec::new()
            }
        };
        if let Err(err) = self.store.save_group_bots(conversation_id, &bots) {
            self.discard_palaces(&created);
            return Err(err);
        }
        self.cleanup_orphan_bot_palaces(&previous_palace_ids);
        self.store.list_group_bots(conversation_id)
    }

    pub(crate) fn cleanup_orphan_bot_palaces(&self, candidate_ids: &[String]) {
        if candidate_ids.is_empty() {
            return;
        }
        let referenced = match self.store.list_all_group_bot_palace_ids() {
            Ok(ids) => ids,
            Err(err) => {
                tracing::warn!(code = err.code(), error = %err, "Failed to query referenced group bot palaces for orphan cleanup");
                return;
            }
        };
        let mut seen = std::collections::HashSet::new();
        for raw in candidate_ids {
            let pid = raw.trim();
            if pid.is_empty()
                || pid == "default"
                || !seen.insert(pid.to_owned())
                || referenced.contains(pid)
            {
                continue;
            }
            let Ok(palace) = self.store.get_palace(pid) else {
                continue;
            };
            if palace.backend != MemoryBackendKind::EmbeddedSqlite {
                continue;
            }
            if self.store.is_palace_mounted(pid).unwrap_or(true) {
                continue;
            }
            if let Err(err) = self.memory.delete_palace(pid) {
                tracing::warn!(code = err.code(), palace_id = %pid, error = %err, "Failed to clean up orphaned bot memory palace");
            }
        }
    }

    fn discard_palaces(&self, palaces: &[String]) {
        for palace in palaces {
            if let Err(err) = self.memory.delete_palace(palace) {
                tracing::warn!(code = err.code(), palace_id = %palace, error = %err, "Could not remove a palace created for a failed member save");
            }
        }
    }

    fn wrap_fanout_sink(&self, sink: Arc<dyn EventSink>) -> Arc<dyn EventSink> {
        Arc::new(FanoutTrackedSink {
            tracker: Arc::clone(&self.background_tracker),
            inner: sink,
        })
    }

    pub async fn start_prompt_fanout(
        &self,
        conversation_id: &str,
        prompt: &str,
        targets: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.pi
            .start_prompt_fanout(
                conversation_id,
                prompt,
                targets,
                self.wrap_fanout_sink(sink),
            )
            .await
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        self.pi.get_fanout_session(session_id, conversation_id)
    }

    pub async fn merge_fanout_branch(
        &self,
        session_id: &str,
        branch_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.pi
            .merge_fanout_branch(session_id, branch_id, self.wrap_fanout_sink(sink))
            .await
    }

    pub async fn discard_fanout(
        &self,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.pi
            .discard_fanout(session_id, self.wrap_fanout_sink(sink))
            .await
    }

    pub fn enqueue_message(
        &self,
        conversation_id: &str,
        content: &str,
        attachments: &[Attachment],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<QueuedMessage> {
        if !self.store.list_group_bots(conversation_id)?.is_empty() {
            return Err(AppError::InvalidInput(
                "Group conversations do not queue messages; send to the group instead".into(),
            ));
        }
        let item = self
            .store
            .enqueue_message(conversation_id, content, attachments)?;
        self.pi.emit_queue_snapshot(conversation_id, sink.as_ref());
        Ok(item)
    }

    pub fn resume_message_queue(
        &self,
        conversation_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<MessageQueueSnapshot> {
        self.pi.resume_message_queue(
            conversation_id,
            Some(self.build_ssh_bridge_callback()),
            sink,
        )
    }
}
