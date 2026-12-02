//! OpenSSH local port forwarding helpers (`crates/drivers/src/ssh/forward.rs`, R12).
//!
//! Resolves local port conflicts honestly by binding `127.0.0.1:<requested>` first and
//! falling back to an OS-assigned available loopback port with an explicit user notice
//! whenever the requested port is occupied.

use std::net::TcpListener;

use kernel::{AppError, AppResult, ErrorClass};

/// Probes `127.0.0.1:<requested>` and falls back to an available loopback port if occupied.
/// Returns `(resolved_local_port, optional_conflict_notice)`.
pub fn pick_local_forward_port(requested: u16) -> AppResult<(u16, Option<String>)> {
    if requested > 0 {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", requested)) {
            drop(listener);
            return Ok((requested, None));
        }
    }

    let fallback_listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|err| {
        AppError::coded(
            "SSH-028",
            ErrorClass::Transient,
            format!(
                "Failed to allocate an available local loopback port for SSH forwarding: {err}"
            ),
        )
    })?;
    let actual = fallback_listener
        .local_addr()
        .map_err(|err| {
            AppError::coded(
                "SSH-028",
                ErrorClass::Transient,
                format!("Failed to read allocated local forward port: {err}"),
            )
        })?
        .port();
    drop(fallback_listener);

    let notice = if requested > 0 {
        Some(format!(
            "Requested local port {requested} was occupied; forwarded on local port {actual} instead (本地端口 {requested} 已被占用，已自动改用 {actual})"
        ))
    } else {
        None
    };
    Ok((actual, notice))
}

/// Formats the `-L` spec `<local_port>:localhost:<remote_port>` for `ssh -O forward/cancel`.
pub fn format_local_forward_spec(local_port: u16, remote_port: u16) -> String {
    format!("{local_port}:localhost:{remote_port}")
}
