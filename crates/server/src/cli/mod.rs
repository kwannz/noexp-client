//! 职责：noexp 原生 CLI 入口，复用桌面组装根、登录流程和诊断能力。
//! 边界与依赖：属于 server 现有 crate，不直接访问凭据或派生进程。
//! 核心不变量：沿用单实例锁和唯一 App Key；日志去 stderr；所有退出路径关闭运行时。

mod args;
mod io;
mod output;
pub mod protocol;
mod session;

pub use io::serve_rpc;

use std::io::{IsTerminal, Write};
use std::sync::Arc;

use app::{AppContext, Command, InstanceLock, SecretBackendMode};
use kernel::{AppError, AppResult, EventSink, HealthCheckStatus, RunEvent, SignInPhase};
use serde_json::json;
use tokio::io::BufReader;

use args::{Action, Args};
use io::write_json;
use output::ChannelSink;

pub async fn main_entry(args: impl IntoIterator<Item = String>) -> u8 {
    let args = match Args::parse(args) {
        Ok(args) => args,
        Err(err) => {
            let _written = writeln!(std::io::stderr(), "{}", kernel::redact(&err.to_string()));
            return 2;
        }
    };
    let rpc = matches!(args.action, Action::Rpc);
    let mut rpc_started = false;
    match execute(args, &mut rpc_started).await {
        Ok(code) => code,
        Err(err) => {
            if rpc && !rpc_started {
                let written = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    write_json(&mut tokio::io::stdout(), &io::error_frame(&err)),
                )
                .await;
                if !matches!(written, Ok(Ok(()))) {
                    tracing::error!(
                        "Could not write the RPC startup error within the output deadline"
                    );
                }
            }
            let _written = writeln!(
                std::io::stderr(),
                "{}: {}",
                err.code(),
                kernel::redact(&err.to_string())
            );
            1
        }
    }
}

async fn execute(args: Args, rpc_started: &mut bool) -> AppResult<u8> {
    if let Action::Help(text) = args.action {
        write!(std::io::stdout(), "{text}")?;
        return Ok(0);
    }
    let secret_mode = SecretBackendMode::from_entrypoint_env()?;
    let _lock = InstanceLock::acquire_for_db(&args.db)?;
    let parent = args
        .db
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    app::init_logging(parent)?;
    let ctx = AppContext::open_desktop(&args.db, secret_mode)?;
    let result = async {
        match args.action {
            Action::Rpc => {
                *rpc_started = true;
                serve_rpc(
                    ctx.clone(),
                    BufReader::new(tokio::io::stdin()),
                    tokio::io::stdout(),
                    args.options,
                )
                .await
            }
            Action::Prompt(prompt) => {
                io::run(
                    ctx.clone(),
                    BufReader::new(tokio::io::stdin()),
                    tokio::io::stdout(),
                    args.options,
                    Some(prompt),
                    std::io::stdin().is_terminal(),
                )
                .await
            }
            Action::Status => {
                let value = ctx
                    .dispatch(Command::NoexpAccountStatus {}, ctx.broadcast_sink())
                    .await?;
                write_json(&mut tokio::io::stdout(), &value).await?;
                Ok(0)
            }
            Action::Diagnose => {
                let report = ctx.run_diagnose().await?;
                let computer = ctx
                    .pi
                    .computer_driver()
                    .ok_or_else(|| AppError::Internal("CLI computer driver is unavailable".into()))?
                    .status()
                    .await;
                let code = u8::from(report.overall == HealthCheckStatus::Error || computer.is_err());
                let computer = match computer {
                    Ok(status) => serde_json::to_value(status)?,
                    Err(err) => {
                        json!({"error": {"code": err.code(), "message": kernel::redact(&err.to_string())}})
                    }
                };
                write_json(
                    &mut tokio::io::stdout(),
                    &json!({"report": report, "computer": computer}),
                )
                .await?;
                Ok(code)
            }
            Action::Login { device_name, open } => login(&ctx, device_name, open).await,
            Action::Help(_) => unreachable!(),
        }
    }
    .await;
    let cleanup = ctx.shutdown().await;
    result.and_then(|code| cleanup.map(|()| code))
}

async fn login(ctx: &AppContext, device_name: String, open: bool) -> AppResult<u8> {
    let (sender, mut events, mut event_overflow) = ChannelSink::channel();
    let sink: Arc<dyn EventSink> = Arc::new(sender);
    let command = Command::NoexpSignInStart {
        device_name,
        callback_copy: app::account::CallbackCopy {
            title_ok: "Signed in".into(),
            body_ok: "Return to noexp in your terminal.".into(),
            title_fail: "Sign-in failed".into(),
            body_fail: "Return to noexp and try again.".into(),
            title_declined: "Sign-in cancelled".into(),
            body_declined: "You can close this page.".into(),
        },
    };
    let payload = serde_json::to_value(command)?;
    let started = if open {
        ctx.dispatch_desktop(payload, Arc::clone(&sink)).await?
    } else {
        ctx.dispatch_raw(payload, Arc::clone(&sink), true).await?
    };
    write_json(&mut tokio::io::stdout(), &started).await?;
    let login_id = started["loginId"]
        .as_str()
        .ok_or_else(|| AppError::Internal("Sign-in returned no login ID".into()))?
        .to_owned();
    loop {
        tokio::select! {
            Some(buffered) = events.recv() => {
                let RunEvent::AccountSignIn(event) = buffered.value else { continue; };
                write_json(&mut tokio::io::stdout(), &event).await?;
                match event.phase {
                    SignInPhase::Done => return Ok(0),
                    SignInPhase::Declined | SignInPhase::Cancelled => return Ok(130),
                    SignInPhase::Failed | SignInPhase::TimedOut => return Ok(1),
                    _ => {}
                }
            }
            changed = event_overflow.changed() => {
                changed.map_err(|_| AppError::Internal("Sign-in event buffer closed".into()))?;
                if let Some(reason) = event_overflow.borrow().clone() { return Err(AppError::Internal(reason)); }
            }
            signal = tokio::signal::ctrl_c() => {
                signal?;
                ctx.dispatch(Command::NoexpSignInCancel { login_id }, sink).await?;
                return Ok(130);
            }
        }
    }
}
