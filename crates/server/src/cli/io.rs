//! 职责：驱动 RPC/单次提示的流式输入、事件输出与取消。
//! 边界与依赖：通过 Session 调用应用；支持真正的 stdin/stdout 和测试双工管道。
//! 核心不变量：RPC stdout 只输出 JSONL；EOF 不遗留等待审批；终态后才发 done。

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use app::AppContext;
use kernel::{AppError, AppResult, AskDecision, EventSink, RunEvent};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use super::protocol::{PromptOptions, RpcInboundFrame, RpcOutboundFrame, RpcOutcome};
use super::session::Session;

pub(super) struct ChannelSink(pub mpsc::UnboundedSender<RunEvent>);
impl EventSink for ChannelSink {
    fn emit(&self, event: RunEvent) {
        if self.0.send(event).is_err() {
            tracing::debug!(module = "CLI", "CLI event reader has closed");
        }
    }
}

pub(super) async fn write_json<W: AsyncWrite + Unpin>(
    writer: &mut W,
    value: &impl serde::Serialize,
) -> AppResult<()> {
    let mut encoded = serde_json::to_vec(value)?;
    encoded.push(b'\n');
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

pub(super) fn error_frame(err: &AppError) -> RpcOutboundFrame {
    RpcOutboundFrame::Error {
        code: err.code().into(),
        message: kernel::redact(&err.to_string()),
    }
}

pub async fn serve_rpc<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    ctx: AppContext,
    input: R,
    output: W,
    defaults: PromptOptions,
) -> AppResult<u8> {
    run(ctx, input, output, defaults, None, false).await
}

pub(super) async fn run<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    ctx: AppContext,
    input: R,
    mut output: W,
    defaults: PromptOptions,
    prompt: Option<String>,
    interactive: bool,
) -> AppResult<u8> {
    let rpc = prompt.is_none();
    let (tx, mut events) = mpsc::unbounded_channel();
    let mut session = Session::new(ctx, Arc::new(ChannelSink(tx)), defaults);
    let result = async {
        if let Some(prompt) = prompt {
            session.accept(RpcInboundFrame::Prompt {
                prompt,
                options: PromptOptions::default(),
            }).await?;
        }
        let mut lines = input.lines();
        let mut eof = false;
        let mut exit_code = 0;
        let mut interrupted = false;
        let mut ask_id = None;
        let mut tick = tokio::time::interval(Duration::from_millis(25));
        loop {
            if (eof || !rpc) && session.idle()? && events.is_empty() {
                break;
            }
            tokio::select! {
                line = lines.next_line(), if !eof && (rpc || ask_id.is_some()) => {
                    match line? {
                        None => {
                            eof = true;
                            if !session.pending_asks().is_empty() {
                                let err = AppError::InvalidInput("Input closed with a pending approval; the reply was cancelled".into());
                                if rpc {
                                    write_json(&mut output, &error_frame(&err)).await?;
                                } else {
                                    writeln!(std::io::stderr(), "{err}")?;
                                }
                                session.cancel()?;
                                exit_code = 1;
                            }
                        }
                        Some(line) => {
                            let frame = if rpc {
                                if line.len() > 1_048_576 {
                                    Err(AppError::InvalidInput("RPC frame exceeds 1 MiB".into()))
                                } else {
                                    serde_json::from_str::<RpcInboundFrame>(&line).map_err(|err| {
                                        AppError::InvalidInput(format!("Invalid RPC frame: {err}"))
                                    })
                                }
                            } else {
                                let decision = if matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                                    AskDecision::ApproveOnce
                                } else {
                                    AskDecision::Deny { note: None }
                                };
                                let request_id = ask_id.take().ok_or_else(|| {
                                    AppError::Internal("Approval input without a request".into())
                                })?;
                                Ok(RpcInboundFrame::ResolveAsk { request_id, decision })
                            };
                            let accepted = match frame {
                                Ok(frame) => session.accept(frame).await,
                                Err(err) => Err(err),
                            };
                            if !rpc && ask_id.is_none() {
                                if let Some(ask) = session.pending_asks().first() {
                                    show_ask(ask)?;
                                    ask_id = Some(ask.request_id.clone());
                                }
                            }
                            if let Err(err) = accepted {
                                exit_code = 1;
                                if rpc {
                                    write_json(&mut output, &error_frame(&err)).await?;
                                } else {
                                    writeln!(std::io::stderr(), "{}", kernel::redact(&err.to_string()))?;
                                }
                            }
                        }
                    }
                }
                Some(event) = events.recv() => {
                    let outcome = session.observe(&event);
                    if rpc {
                        write_json(&mut output, &RpcOutboundFrame::Event { event: event.clone() }).await?;
                    } else {
                        match &event {
                            RunEvent::Delta(delta) => {
                                output.write_all(delta.delta.as_bytes()).await?;
                                output.flush().await?;
                            }
                            RunEvent::Error(err) => writeln!(std::io::stderr(), "{}", kernel::redact(&err.message))?,
                            RunEvent::AskRequired(ask) => {
                                if interactive && !eof {
                                    if ask_id.is_none() {
                                        show_ask(ask)?;
                                        ask_id = Some(ask.request_id.clone());
                                    }
                                } else {
                                    writeln!(std::io::stderr(), "Approval required: {}. Use --rpc to send resolve_ask, or run in a terminal.", ask.summary)?;
                                    session.cancel()?;
                                    exit_code = 1;
                                }
                            }
                            _ => {}
                        }
                    }
                    if rpc && eof && matches!(event, RunEvent::AskRequired(_)) {
                        write_json(&mut output, &error_frame(&AppError::InvalidInput("Approval requires an open RPC input; reply cancelled".into()))).await?;
                        session.cancel()?;
                        exit_code = 1;
                    }
                    if let Some(outcome) = outcome {
                        if let Some(run_id) = event.run_id() {
                            session.ctx.pi.wait_for_run(run_id).await?;
                        }
                        exit_code = match outcome {
                            RpcOutcome::Completed => exit_code,
                            RpcOutcome::Cancelled if exit_code == 0 => 130,
                            RpcOutcome::Failed => 1,
                            RpcOutcome::Cancelled => exit_code,
                        };
                        if rpc {
                            write_json(&mut output, &RpcOutboundFrame::Done { outcome }).await?;
                        } else {
                            output.write_all(b"\n").await?;
                            output.flush().await?;
                        }
                    }
                }
                signal = tokio::signal::ctrl_c(), if !interrupted => {
                    signal?;
                    interrupted = true;
                    eof = true;
                    session.cancel()?;
                    exit_code = 130;
                }
                _ = tick.tick(), if eof || !rpc => {}
            }
        }
        Ok(exit_code)
    }
    .await;
    let cleanup = session.shutdown().await;
    match (result, cleanup) {
        (Err(err), Err(cleanup_err)) => {
            tracing::error!(error = %cleanup_err, "CLI cleanup failed after an I/O error");
            Err(err)
        }
        (Err(err), _) | (_, Err(err)) => Err(err),
        (Ok(code), Ok(())) => Ok(code),
    }
}

fn show_ask(ask: &kernel::AskRequest) -> AppResult<()> {
    writeln!(
        std::io::stderr(),
        "\n{}\n{}\nApprove once? [y/N]",
        ask.summary,
        ask.why_asked
    )?;
    Ok(())
}
