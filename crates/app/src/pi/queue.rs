//! 职责：实现 `PiRuntime` 的会话消息队列调度、中期插入（`inject_run_message`）、终态自动续跑与失败/取消暂停（`queue.rs`）。
//! 边界与依赖：位于 `crates/app/src/pi`，作为 `PiRuntime` 的方法扩展编排 `store::SqliteStore` 队列事务与 `EventSink` 快照广播。
//! 核心不变量/约束：活跃运行或压缩期间绝不并发领取待发消息；中期插入校验未重复投递；回合取消或失败时自动暂停非空队列。

use std::sync::Arc;
use std::time::Duration;

use kernel::{
    AppError, AppResult, EventSink, MessageQueueSnapshot, QueuedMessageStatus, RunEvent,
    RunStartedResponse, SendMessageRequest,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::bridge::SshExecCallback;
use super::runtime::{lock_std, PiRuntime, RootTerminalKind, SteerInjection};

impl PiRuntime {
    pub fn emit_queue_snapshot(&self, conversation_id: &str, sink: &dyn EventSink) {
        if let Ok(snap) = self.store().list_message_queue(conversation_id) {
            sink.emit(RunEvent::QueueUpdated(snap));
        }
    }

    pub(super) fn unstage_scheduled_queue_id(&self, run_id: &str, qid: &str) {
        let runs = lock_std(&self.inner.active_runs);
        if let Some(ctrl) = runs.iter().find(|r| r.run_id == run_id) {
            lock_std(&ctrl.scheduled_queue_ids).retain(|id| id != qid);
        }
    }

    pub fn resume_message_queue(
        &self,
        conversation_id: &str,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<MessageQueueSnapshot> {
        let snap = self
            .store()
            .set_message_queue_paused(conversation_id, false, None)?;
        sink.emit(RunEvent::QueueUpdated(snap));
        let _started =
            self.dispatch_next_queued_if_ready(conversation_id, ssh_cb, Arc::clone(&sink))?;
        let latest = self.store().list_message_queue(conversation_id)?;
        sink.emit(RunEvent::QueueUpdated(latest.clone()));
        Ok(latest)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn inject_run_message(
        &self,
        conversation_id: &str,
        run_id: Option<&str>,
        content: String,
        queued_message_id: Option<&str>,
        delivery_mode: kernel::PiQueueDeliveryMode,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        let clean_conv = conversation_id.trim();
        if clean_conv.is_empty() {
            return Err(AppError::InvalidInput(
                "inject requires a non-empty conversation_id".to_string(),
            ));
        }
        let explicit_qid = queued_message_id.map(str::trim).filter(|s| !s.is_empty());
        let (mut eff_content, mut eff_attachments) = if let Some(qid) = explicit_qid {
            let saved = self
                .store()
                .list_message_queue(clean_conv)?
                .items
                .into_iter()
                .find(|item| item.id == qid && item.status == QueuedMessageStatus::Pending)
                .ok_or_else(|| {
                    AppError::NotFound(
                        "The queued message is no longer pending in this conversation.".to_string(),
                    )
                })?;
            (saved.content, saved.attachments)
        } else {
            if content.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "Injected message content cannot be empty".to_string(),
                ));
            }
            (content, Vec::new())
        };

        let explicit_rid = run_id.map(str::trim).filter(|s| !s.is_empty());
        let target_ctrl = {
            let runs = lock_std(&self.inner.active_runs);
            if let Some(qid) = explicit_qid {
                if runs
                    .iter()
                    .any(|r| lock_std(&r.scheduled_queue_ids).iter().any(|s| s == qid))
                {
                    return Err(AppError::InvalidInput(
                        "This queued message is already scheduled for delivery.".to_string(),
                    ));
                }
            }
            runs.iter()
                .rev()
                .find(|r| {
                    r.is_root_run
                        && r.conversation_id == clean_conv
                        && explicit_rid.is_none_or(|rid| rid == r.run_id)
                })
                .map(|r| {
                    (
                        r.run_id.clone(),
                        r.steer_tx.clone(),
                        Arc::clone(&r.scheduled_queue_ids),
                        r.has_direct_delegations,
                    )
                })
        };

        if let Some((active_rid, Some(steer_tx), sched_ids, has_direct_del)) = target_ctrl {
            let mut eff_qid = explicit_qid.map(str::to_string);
            if eff_qid.is_none() && !has_direct_del {
                let saved = self
                    .store()
                    .enqueue_message(clean_conv, &eff_content, &[])?;
                eff_content = saved.content;
                eff_attachments = saved.attachments;
                eff_qid = Some(saved.id);
                self.emit_queue_snapshot(clean_conv, sink.as_ref());
            }
            if let Some(ref qid) = eff_qid {
                lock_std(&sched_ids).push(qid.clone());
            }
            let (ack_tx, ack_rx) = if has_direct_del {
                (None, None)
            } else {
                let (tx, rx) = tokio::sync::oneshot::channel();
                (Some(tx), Some(rx))
            };
            if steer_tx
                .send(SteerInjection {
                    content: eff_content.clone(),
                    attachments: eff_attachments.clone(),
                    queued_message_id: eff_qid.clone(),
                    delivery_mode,
                    ack_tx,
                })
                .is_ok()
            {
                if let Some(rx) = ack_rx {
                    let _acked = tokio::time::timeout(Duration::from_secs(3), rx).await;
                }
                return Ok(json!({ "mode": "queued_into_active_run", "runId": active_rid }));
            }
            if let Some(ref qid) = eff_qid {
                lock_std(&sched_ids).retain(|id| id != qid);
            }
        }

        if explicit_rid.is_some() || explicit_qid.is_some() {
            return Err(AppError::InvalidInput(
                "The selected reply is no longer running in this conversation.".to_string(),
            ));
        }

        let conv = self.store().get_conversation(clean_conv)?;
        let (started, gate) = self.spawn_send_message_gated(
            SendMessageRequest {
                conversation_id: clean_conv.to_string(),
                parent_id: None,
                content: eff_content,
                model: Some(conv.active_model),
                skill_id: conv.skill_id,
                attachments: eff_attachments,
                enable_thinking: conv.reasoning_effort.is_thinking(),
                enable_browser: false,
                reasoning_effort: Some(conv.reasoning_effort),
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            },
            None,
            ssh_cb,
            Arc::clone(&sink),
        )?;
        gate.release();
        Ok(json!({
            "mode": "started_new_run",
            "runId": started.run_id,
            "assistantMessageId": started.assistant_message_id,
        }))
    }

    pub(crate) fn on_root_turn_finished(
        &self,
        run_id: &str,
        conversation_id: &str,
        kind: RootTerminalKind,
        ssh_cb: Option<SshExecCallback>,
        sink: &Arc<dyn EventSink>,
    ) {
        let completed_queued = self
            .store()
            .complete_dispatched_queued_message(run_id)
            .ok()
            .flatten()
            .is_some();
        let recovered_orphans = self
            .store()
            .recover_orphaned_dispatched_messages()
            .map(|v| !v.is_empty())
            .unwrap_or(false);

        if self.is_compacting(conversation_id) {
            if completed_queued || recovered_orphans {
                self.emit_queue_snapshot(conversation_id, sink.as_ref());
            }
            return;
        }

        if kind == RootTerminalKind::Completed {
            match self.dispatch_next_queued_if_ready(conversation_id, ssh_cb, Arc::clone(sink)) {
                Ok(Some(_)) => {}
                Ok(None) if completed_queued || recovered_orphans => {
                    self.emit_queue_snapshot(conversation_id, sink.as_ref());
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(module = "PI", conversation_id, error = %err, "Auto-dispatch of next queued message failed");
                }
            }
            return;
        }

        let pause_reason = match kind {
            RootTerminalKind::Cancelled => "Previous run was cancelled",
            RootTerminalKind::Failed | RootTerminalKind::Completed => "Previous run failed",
        };
        if let Ok(snap) = self.store().list_message_queue(conversation_id) {
            if snap.paused {
                sink.emit(RunEvent::QueueUpdated(snap));
            } else if snap
                .items
                .iter()
                .any(|item| item.status == QueuedMessageStatus::Pending)
            {
                if let Ok(paused_snap) =
                    self.store()
                        .set_message_queue_paused(conversation_id, true, Some(pause_reason))
                {
                    sink.emit(RunEvent::QueueUpdated(paused_snap));
                }
            }
        }
    }

    pub(crate) fn dispatch_next_queued_if_ready(
        &self,
        conversation_id: &str,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Option<RunStartedResponse>> {
        // Claiming the FIFO head and registering its run share the existing lifecycle lock.
        let lifecycle = lock_std(&self.inner.lifecycle_gate);
        if self.is_conversation_active(conversation_id) || self.is_compacting(conversation_id) {
            return Ok(None);
        }
        let candidate_run_id = Uuid::new_v4().to_string();
        let Some(queued) =
            self.store()
                .claim_queued_message(conversation_id, &candidate_run_id, None)?
        else {
            return Ok(None);
        };
        let fail_and_pause = |err: AppError| -> AppResult<Option<RunStartedResponse>> {
            let _recovered = self.store().recover_orphaned_dispatched_messages();
            let _paused = self.store().set_message_queue_paused(
                conversation_id,
                true,
                Some(&format!("Failed to start queued run: {err}")),
            );
            self.emit_queue_snapshot(conversation_id, sink.as_ref());
            Err(err)
        };
        let conv = match self.store().get_conversation(conversation_id) {
            Ok(c) => c,
            Err(err) => {
                drop(lifecycle);
                return fail_and_pause(err);
            }
        };
        let parent_id = self
            .store()
            .get_active_path(conversation_id)
            .ok()
            .and_then(|p| p.last().map(|n| n.id.clone()));

        let req = SendMessageRequest {
            conversation_id: conversation_id.to_string(),
            parent_id,
            content: queued.content,
            model: Some(conv.active_model),
            skill_id: conv.skill_id,
            attachments: queued.attachments,
            enable_thinking: conv.reasoning_effort.is_thinking(),
            enable_browser: false,
            reasoning_effort: Some(conv.reasoning_effort),
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        };

        let admitted = self.spawn_send_message_under_lifecycle_gate(
            req,
            Some(candidate_run_id),
            ssh_cb,
            Arc::clone(&sink),
            &lifecycle,
        );
        drop(lifecycle);
        match admitted {
            Ok((started, gate)) => {
                self.emit_queue_snapshot(conversation_id, sink.as_ref());
                gate.release();
                Ok(Some(started))
            }
            Err(err) => fail_and_pause(err),
        }
    }
}
