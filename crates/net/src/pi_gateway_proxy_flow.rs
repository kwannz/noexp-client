//! 职责：承载 `PiGatewayProxy` 单回合执行、SSE/JSON 响应封装与有界重试（由 `pi_gateway_proxy` 组合）。
//! 边界与依赖：作为 `pi_gateway_proxy` 的子模块，复用父模块的上游准备、脱敏与响应 helper。
//! 核心不变量：每回合独立凭据/客户端，取消即释放，密钥只在内存中。

use super::*;

struct CancelOnDropStream {
    rx: mpsc::UnboundedReceiver<Result<Bytes, Infallible>>,
    completed: Arc<AtomicBool>,
    cancel_tx: watch::Sender<bool>,
}

impl Stream for CancelOnDropStream {
    type Item = Result<Bytes, Infallible>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

impl Drop for CancelOnDropStream {
    fn drop(&mut self) {
        if !self.completed.load(Ordering::Acquire) {
            self.cancel_tx.send_replace(true);
        }
    }
}

struct TurnResponder {
    stream_mode: bool,
    head_tx: Option<oneshot::Sender<Response>>,
    sse_tx: Option<mpsc::UnboundedSender<Result<Bytes, Infallible>>>,
    stream_completed: Arc<AtomicBool>,
    run_cancel_tx: watch::Sender<bool>,
    accepted: bool,
    encoder: ResponsesSseEncoder,
}

impl TurnResponder {
    fn new(
        stream_mode: bool,
        head_tx: oneshot::Sender<Response>,
        run_cancel_tx: watch::Sender<bool>,
        model: &str,
    ) -> Self {
        Self {
            stream_mode,
            head_tx: Some(head_tx),
            sse_tx: None,
            stream_completed: Arc::new(AtomicBool::new(false)),
            run_cancel_tx,
            accepted: false,
            encoder: ResponsesSseEncoder::new(model),
        }
    }

    fn ensure_open(&mut self) {
        if self.accepted {
            return;
        }
        self.accepted = true;
        if !self.stream_mode {
            return;
        }
        let Some(head_tx) = self.head_tx.take() else {
            return;
        };
        let (sse_tx, sse_rx) = mpsc::unbounded_channel();
        let body = Body::from_stream(CancelOnDropStream {
            rx: sse_rx,
            completed: Arc::clone(&self.stream_completed),
            cancel_tx: self.run_cancel_tx.clone(),
        });
        let headers = [
            (header::CONTENT_TYPE, "text/event-stream; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ];
        drop(head_tx.send((StatusCode::OK, headers, body).into_response()));
        if let Some(frame) = self.encoder.encode_start() {
            drop(sse_tx.send(Ok(frame)));
        }
        self.sse_tx = Some(sse_tx);
    }

    fn send_frames(&self, frames: Vec<Bytes>) {
        if let Some(ref tx) = self.sse_tx {
            for frame in frames {
                drop(tx.send(Ok(frame)));
            }
        }
    }

    fn close_sse(&mut self) {
        self.stream_completed.store(true, Ordering::Release);
        self.sse_tx = None;
    }

    fn on_delta(&mut self, reasoning_delta: &str, text_delta: &str) {
        self.ensure_open();
        let frames = self.encoder.encode_delta(reasoning_delta, text_delta);
        self.send_frames(frames);
    }

    fn finish_completed(&mut self, out: &StreamAttemptOutput, declared_tools: &[String]) {
        self.ensure_open();
        let (frames, done_json) = self.encoder.encode_completed(out, declared_tools);
        if !self.stream_mode {
            if let Some(tx) = self.head_tx.take() {
                drop(tx.send((StatusCode::OK, Json(done_json)).into_response()));
            }
            return;
        }
        self.send_frames(frames);
        self.close_sse();
    }

    fn finish_error(&mut self, err: &AppError, detail: &str) {
        match self.head_tx.take() {
            Some(tx) => drop(tx.send(app_error_response(err, detail))),
            None => {
                let frame = self.encoder.encode_error(err.code(), detail);
                self.send_frames(vec![frame]);
                self.close_sse();
            }
        }
    }

    fn finish_cancelled(&mut self) {
        match self.head_tx.take() {
            Some(tx) => drop(tx.send(cancelled_response())),
            None => self.close_sse(),
        }
    }
}

pub(super) async fn execute_turn_with_retries(
    state: Arc<ProxyState>,
    slot: Arc<ActiveRunSlot>,
    parsed: ParsedResponsesRequest,
    initial_head_tx: oneshot::Sender<Response>,
    req_cancel_tx: watch::Sender<bool>,
    mut req_cancel_rx: watch::Receiver<bool>,
) {
    let (mut head_holder, mut retries_used, mut oauth_refreshed) =
        (Some(initial_head_tx), 0_u32, false);
    while let Some(head_tx) = head_holder.take() {
        if *req_cancel_rx.borrow() || *slot.run_cancel_rx.borrow() {
            drop(head_tx.send(cancelled_response()));
            return;
        }
        let (turn_client, config, secrets) = match prepare_upstream(&state, &slot).await {
            Ok(ready) => ready,
            Err((e, detail)) => {
                emit_terminal(&slot, e.code(), &detail, false);
                drop(head_tx.send(app_error_response(&e, &detail)));
                return;
            }
        };
        let secret_refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let responder = Mutex::new(TurnResponder::new(
            parsed.stream,
            head_tx,
            req_cancel_tx.clone(),
            &parsed.model,
        ));
        let on_accepted = || {
            lock_mutex(&responder).ensure_open();
            Ok(())
        };
        let on_delta = |r: &str, t: &str| lock_mutex(&responder).on_delta(r, t);
        let on_notice = |code: &'static str, detail: &'static str| {
            emit_sideband(
                &slot,
                PiProxyEvent::Notice {
                    code: code.to_owned(),
                    detail: scrub_secrets(detail, &secret_refs),
                },
            );
        };
        // Preserve `slot.run_cancel_rx` channel identity for CE-11 WS reuse across turns; race `req_cancel_rx` for HTTP disconnect.
        let mut slot_cancel_rx = slot.run_cancel_rx.clone();
        let model_req = ModelStreamRequest {
            directory_wait: Duration::ZERO,
            config: &config,
            model: &parsed.model,
            instructions: &parsed.instructions,
            input: parsed.input.as_slice().into(),
            tools: &parsed.tools,
            reasoning_effort: parsed.reasoning_effort,
            on_accepted: Some(&on_accepted),
            on_notice: Some(&on_notice),
            prompt_cache_key: parsed.prompt_cache_key.as_deref(),
        };
        let turn_outcome = tokio::select! {
            biased;
            _ = req_cancel_rx.wait_for(|c| *c) => None,
            res = turn_client.stream_turn(model_req, &mut slot_cancel_rx, &on_delta) => Some(res),
        };
        let err = match turn_outcome {
            None => return lock_mutex(&responder).finish_cancelled(),
            Some(Ok(out)) if out.cancelled => return lock_mutex(&responder).finish_cancelled(),
            Some(Ok(out)) => {
                emit_sideband(&slot, PiProxyEvent::Usage(out.reported_usage));
                return lock_mutex(&responder).finish_completed(&out, &parsed.declared_tools);
            }
            Some(Err(err)) => err,
        };
        let (was_accepted, recovered_tx) = {
            let mut g = lock_mutex(&responder);
            let acc =
                g.accepted || !err.partial_content.is_empty() || !err.partial_reasoning.is_empty();
            (acc, (!acc).then(|| g.head_tx.take()).flatten())
        };
        if was_accepted {
            let detail = scrub_secrets(err.error.detail(), &secret_refs);
            emit_terminal(&slot, err.error.code(), &detail, true);
            return lock_mutex(&responder).finish_error(&err.error, &detail);
        }
        let Some(tx) = recovered_tx else { return };
        if try_refresh_oauth_once(
            &state,
            &slot,
            &mut oauth_refreshed,
            &err.error,
            &secret_refs,
        )
        .await
        {
            head_holder = Some(tx);
            continue;
        }
        if retries_used < MAX_BOUNDED_RATE_LIMIT_RETRIES && is_bounded_rate_limit_retry(&err) {
            retries_used += 1;
            let (code, wait) = (
                err.error.code().to_owned(),
                err.retry_after.unwrap_or(Duration::ZERO),
            );
            emit_sideband(
                &slot,
                PiProxyEvent::TransientError {
                    code: code.clone(),
                    retry_after: Some(wait),
                },
            );
            if !sleep_or_cancel(wait, &mut slot_cancel_rx, &mut req_cancel_rx).await {
                drop(tx.send(cancelled_response()));
                return;
            }
            emit_sideband(
                &slot,
                PiProxyEvent::AttemptReset {
                    attempt: retries_used + 1,
                    reason_code: code,
                },
            );
            head_holder = Some(tx);
            continue;
        }
        let detail = scrub_secrets(err.error.detail(), &secret_refs);
        emit_terminal(&slot, err.error.code(), &detail, false);
        drop(tx.send(app_error_response(&err.error, &detail)));
        return;
    }
}

async fn sleep_or_cancel(
    duration: Duration,
    slot_cancel_rx: &mut watch::Receiver<bool>,
    req_cancel_rx: &mut watch::Receiver<bool>,
) -> bool {
    if *slot_cancel_rx.borrow() || *req_cancel_rx.borrow() {
        return false;
    }
    if duration.is_zero() {
        tokio::task::yield_now().await;
        return !*slot_cancel_rx.borrow() && !*req_cancel_rx.borrow();
    }
    let survived = tokio::select! {
        biased;
        cancelled = async { req_cancel_rx.wait_for(|c| *c).await.is_ok() } => !cancelled,
        cancelled = async { slot_cancel_rx.wait_for(|c| *c).await.is_ok() } => !cancelled,
        () = tokio::time::sleep(duration) => true,
    };
    survived && !*slot_cancel_rx.borrow() && !*req_cancel_rx.borrow()
}

fn emit_sideband(slot: &ActiveRunSlot, event: PiProxyEvent) {
    drop(slot.sideband_tx.send(event));
}

fn emit_terminal(slot: &ActiveRunSlot, code: &str, detail: &str, upstream_accepted: bool) {
    emit_sideband(
        slot,
        PiProxyEvent::TerminalError {
            code: code.into(),
            detail: detail.into(),
            upstream_accepted,
        },
    );
}
