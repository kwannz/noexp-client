//! The shared auxiliary model call (CORE-05) for context compaction and prompt text generation.

use std::time::Duration;

use tokio::sync::watch;

use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, ModelClient, ModelStreamRequest,
    StreamAttemptOutput,
};

/// Time limit for the short auxiliary tasks (prompt enhancement, commit messages, branch names).
/// Context compaction passes no limit: it summarises an arbitrarily long
/// slice and is ended by its caller's cancel instead.
const AUX_TURN_TIMEOUT: Duration = Duration::from_secs(20);

/// Prompt enhancement, commit messages and branch names share the key check, Terra model and
/// 20-second timeout. `op_label` names the operation in error text.
pub(crate) async fn aux_turn(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    system_prompt: &str,
    user_prompt: &str,
    op_label: &str,
) -> AppResult<String> {
    let req = ModelStreamRequest::auxiliary(config, system_prompt, user_prompt);
    Ok(
        aux_request(model_client, req, op_label, Some(AUX_TURN_TIMEOUT), None)
            .await?
            .content,
    )
}

/// [`aux_turn`] for a caller that builds the request itself and reads the whole reply: the
/// compaction summary sends a reminder after a reply that missed its template and checks how
/// the reply ended (CTX-SUM-01). `req` must come from `ModelStreamRequest::auxiliary`.
pub(crate) async fn aux_request(
    model_client: &dyn ModelClient,
    req: ModelStreamRequest<'_>,
    op_label: &str,
    timeout: Option<Duration>,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> AppResult<StreamAttemptOutput> {
    if req.config.api_key.trim().is_empty()
        && !req
            .config
            .providers
            .iter()
            .any(|provider| provider.enabled && !provider.api_key.trim().is_empty())
    {
        return Err(AppError::coded(
            "NET-030",
            ErrorClass::UserFixable,
            format!("Gateway URL and API key must be configured before {op_label}."),
        ));
    }
    let (_never_cancelled_tx, mut never_cancelled_rx) = watch::channel(false);
    let cancel_rx = cancel_rx.unwrap_or(&mut never_cancelled_rx);
    let turn = model_client.stream_turn(req, cancel_rx, &|_, _| {});
    let attempt = match timeout {
        None => turn.await,
        Some(limit) => match tokio::time::timeout(limit, turn).await {
            Ok(res) => res,
            Err(_elapsed) => {
                return Err(AppError::coded(
                    "NET-031",
                    ErrorClass::Transient,
                    format!("{op_label} timed out after {}s", limit.as_secs()),
                ));
            }
        },
    };

    // A gateway answer keeps its own class (quota and auth denials are UserFixable);
    // a transport failure that never produced one is Transient.
    let output = attempt.map_err(|attempt_err| match attempt_err.upstream_response_class {
        Some(class) => AppError::coded(
            "NET-032",
            class,
            format!("{op_label} failed: {}", attempt_err.error),
        ),
        None => AppError::coded(
            "NET-031",
            ErrorClass::Transient,
            format!("{op_label} request failed: {}", attempt_err.error),
        ),
    })?;
    if output.cancelled {
        return Err(AppError::Cancelled(format!("{op_label} cancelled")));
    }
    Ok(output)
}
