//! 职责：执行图像生成模型（`ModelKind::Image`）的异步回合，调用 `/v1/images/generations` 并将结果落盘为助手消息图片附件。
//! 边界与依赖：归属 `crates/app/src/pi`，复用 `PiRuntime`、`PiRunSequencer`、`net::HttpModelClient::generate_image` 与 `store::SqliteStore`。
//! 核心不变量/约束：严格遵循 `ActiveRunDropGuard` 清理与 `PiRunSequencer` 终态单调性；支持中途取消返回 `RUN-499`；失败时显式上报错误码绝不静默降级。

use std::sync::Arc;

use kernel::{AppResult, Attachment, EventSink, RunPhase};
use tokio::sync::oneshot;
use uuid::Uuid;

use super::runtime::{PiRuntime, RootTerminalKind};
use super::turn_exec::PreparedRootTurn;

impl PiRuntime {
    pub(super) async fn execute_image_turn(
        &self,
        mut turn: PreparedRootTurn,
        start_rx: oneshot::Receiver<()>,
        sink: Arc<dyn EventSink>,
    ) {
        let _gate = start_rx.await;
        let (run_id, conv_id, sequencer) = (
            turn.run_id.clone(),
            turn.conversation_id.clone(),
            turn.sequencer.clone(),
        );
        let run_guard = self.active_run_drop_guard(&run_id);

        sequencer.record_trace("run_start", None, &format!("image_model={}", turn.model_id));
        sequencer.emit_phase(RunPhase::Streaming, None);
        self.save_root_run_phase(&turn, RunPhase::Streaming);

        let terminal_kind = match self.drive_image_turn_inner(&mut turn, &sequencer).await {
            Ok(kind) => kind,
            Err(err) => {
                let _rewrote = self.commit_root_projection(&turn, &sequencer, false, true);
                self.save_root_run_phase(&turn, RunPhase::Failed);
                sequencer.finish_failed(
                    err.code(),
                    err.class(),
                    err.detail().to_string(),
                    None,
                    None,
                );
                RootTerminalKind::Failed
            }
        };

        drop(run_guard);
        self.on_root_turn_finished(&run_id, &conv_id, terminal_kind, turn.ssh_cb, &sink);
    }

    async fn drive_image_turn_inner(
        &self,
        turn: &mut PreparedRootTurn,
        sequencer: &super::sequencer::PiRunSequencer,
    ) -> AppResult<RootTerminalKind> {
        let cfg = self.store().get_config()?;
        let prompt = turn.user_node.content.trim().to_string();
        let mut cancel_rx = turn.cancel_rx.clone();

        let generated = tokio::select! {
            res = self.inner.model_client.generate_image(&cfg, &turn.model_id, &prompt) => res?,
            Ok(_) = cancel_rx.wait_for(|c| *c) => {
                let _rewrote = self.commit_root_projection(turn, sequencer, false, true);
                self.save_root_run_phase(turn, RunPhase::Cancelled);
                sequencer.finish_cancelled(Some("Image generation cancelled".to_string()));
                return Ok(RootTerminalKind::Cancelled);
            }
        };

        let ext = match generated.mime_type.as_str() {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => "png",
        };
        let safe_model: String = turn
            .model_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let attachment = Attachment {
            id: Uuid::new_v4().to_string(),
            kind: "image".to_string(),
            name: format!("{safe_model}.{ext}"),
            mime_type: generated.mime_type,
            data_url_or_path: generated.data_url,
            size_bytes: generated.size_bytes as u64,
        };

        let caption = match generated
            .revised_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(revised) => revised.to_string(),
            None => format!("Generated with `{}`.", turn.model_id),
        };

        self.store().update_message_content_and_attachments(
            &turn.assistant_message_id,
            &caption,
            &[attachment],
        )?;
        sequencer.emit_delta(&caption);
        let _rewrote = self.commit_root_projection(turn, sequencer, false, false)?;
        self.save_root_run_phase(turn, RunPhase::Completed);
        let budget = self.store().get_token_budget(&turn.conversation_id)?;
        sequencer.finish_completed(None, budget, None);
        Ok(RootTerminalKind::Completed)
    }
}
