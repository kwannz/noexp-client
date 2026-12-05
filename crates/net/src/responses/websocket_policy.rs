//! 职责：分类 WS-LIVE-FIX-01 关闭诊断并决定安全降级、陈旧连接恢复或终止。
//! 边界与依赖：仅供 websocket 模块使用，复用 kernel 脱敏器与请求密钥擦除函数。
//! 核心不变量：诊断先脱敏后截断至 256 字节；已有输出绝不重发；仅明确禁用 WS 才固定使用 HTTP。

use super::{
    Accumulator, AttemptFailure, ErrorClass, LaneState, Outcome, WsCloseDiagnostic,
    WsCloseDisposition,
};
use crate::responses::request::scrub_secrets;
use crate::responses::{WS_HTTP_FALLBACK_CODE, WS_HTTP_FALLBACK_NOTICE};
use std::sync::OnceLock;

// sub2api openai_ws_forwarder_ingress.go 的明确传输能力拒绝；不按模糊关键词放行 1008。
const WS_DISABLED: &str = "websocket mode is disabled for this account";

impl WsCloseDiagnostic {
    pub(super) fn new(
        code: Option<u16>,
        reason: &str,
        progress_events: u64,
        reused_socket: bool,
        proxy_active: bool,
        secrets: &[&str],
    ) -> Self {
        let mut secrets: Vec<_> = secrets
            .iter()
            .flat_map(|s| [*s, s.trim()])
            .filter(|s| !s.is_empty())
            .collect();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        let reason = kernel::redact(&scrub_secrets(reason, &secrets));
        static COOKIES: OnceLock<regex::Regex> = OnceLock::new();
        let cookies = COOKIES.get_or_init(|| {
            regex::Regex::new(r#"(?i)\b(?:set-cookie|cookie)["']?\s*[:=][^\r\n]*"#)
                .expect("cookie header pattern")
        });
        let reason = cookies.replace_all(&reason, "Cookie: [REDACTED]");
        let mut reason: String = reason
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        reason.truncate(reason.floor_char_boundary(256));
        Self {
            code,
            reason,
            progress_events,
            reused_socket,
            proxy_active,
        }
    }

    fn message(&self) -> String {
        format!("Responses WebSocket closed before completion (close_code={}, progress_events={}, reused_socket={}, proxy_active={}): {}",
            self.code.map_or_else(|| "none".into(), |code| code.to_string()), self.progress_events, self.reused_socket, self.proxy_active, self.reason)
    }

    pub(super) fn disposition(&self) -> WsCloseDisposition {
        if self.progress_events > 0 {
            return WsCloseDisposition::MidStreamInterrupted {
                message: self.message(),
            };
        }
        if self.reused_socket && matches!(self.code, None | Some(1000 | 1001)) {
            return WsCloseDisposition::RetryFreshSocket;
        }
        let disabled = self.code == Some(1008) && self.reason == WS_DISABLED;
        if disabled || matches!(self.code, None | Some(1001 | 1006 | 1011 | 1012 | 1013)) {
            return WsCloseDisposition::FallbackToHttp {
                code: WS_HTTP_FALLBACK_CODE,
                notice: format!("{WS_HTTP_FALLBACK_NOTICE} {}", self.message()),
                mark_lane_http_only: disabled,
            };
        }
        WsCloseDisposition::TerminalUserFixable {
            message: self.message(),
        }
    }

    fn log(&self, code: &str, action: &str, detail: &str) {
        tracing::warn!(code, action, close_code = ?self.code, reason = %self.reason,
            progress_events = self.progress_events, reused_socket = self.reused_socket,
            proxy_active = self.proxy_active, detail, "Responses WebSocket interrupted");
    }

    pub(super) fn finish(
        &self,
        acc: &Accumulator<'_>,
        lane: &mut LaneState,
    ) -> Result<Outcome, AttemptFailure> {
        lane.socket = None;
        lane.previous = None;
        match self.disposition() {
            WsCloseDisposition::FallbackToHttp {
                code,
                notice,
                mark_lane_http_only,
            } => {
                self.log(code, "fallback_http", &notice);
                lane.http_only = mark_lane_http_only;
            }
            WsCloseDisposition::RetryFreshSocket => {
                // 零进展旧连接直接切 HTTP，一次恢复，避免额外握手消耗本轮首字节时限。
                self.log(
                    WS_HTTP_FALLBACK_CODE,
                    "stale_socket_http",
                    WS_HTTP_FALLBACK_NOTICE,
                );
            }
            WsCloseDisposition::TerminalUserFixable { message } => {
                let mut error = acc.error(message.clone());
                error.error =
                    kernel::AppError::coded(error.error.code(), ErrorClass::UserFixable, message);
                error.upstream_response_class = Some(ErrorClass::UserFixable);
                self.log(error.error.code(), "terminal", error.error.detail());
                return Err(error.into());
            }
            WsCloseDisposition::MidStreamInterrupted { message } => {
                let error = acc.error(message);
                self.log(error.error.code(), "interrupted", error.error.detail());
                return Err(error.into());
            }
        }
        Ok(Outcome::UseHttp {
            notify: true,
            accepted: acc.accepted,
        })
    }
}
