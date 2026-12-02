//! What the account commands take and return. Every DTO is built from scratch: none carries a
//! token, a key, the OAuth client id, the PKCE verifier or a gateway message.
use kernel::{AppError, AppResult, ErrorClass};
use net::account::CallbackPage;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const DEVICE_NAME_MAX_CHARS: usize = 60;
const CALLBACK_TEXT_MAX_CHARS: usize = 200;

fn invalid_input(detail: impl Into<String>) -> AppError {
    AppError::coded("ACC-031", ErrorClass::UserFixable, detail)
}

/// Format characters (Unicode `Cf`), which include the bidirectional and zero-width controls.
fn is_format_char(ch: char) -> bool {
    matches!(ch as u32,
        0x00AD | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2
        | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F
        | 0xFEFF | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F
        | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F)
}

/// Private-use characters (Unicode `Co`).
fn is_private_use(ch: char) -> bool {
    matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

/// The one device-name rule (contract §5 `device_name`): trimmed, 1 to 60 characters, no
/// control, format (bidirectional, zero-width), private-use, line or paragraph separator
/// characters. Breaking it is `ACC-031`.
pub(crate) fn validate_device_name(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    let count = name.chars().count();
    if count == 0 || count > DEVICE_NAME_MAX_CHARS {
        return Err(invalid_input(format!(
            "The device name must be 1 to {DEVICE_NAME_MAX_CHARS} characters"
        )));
    }
    if name.chars().any(|ch| {
        ch.is_control()
            || is_format_char(ch)
            || is_private_use(ch)
            || ch == '\u{2028}'
            || ch == '\u{2029}'
    }) {
        return Err(invalid_input(
            "The device name contains an invisible or control character",
        ));
    }
    Ok(name.to_string())
}

/// The callback page texts in the user's language, sent by the UI when the sign-in starts so
/// that no interface text is written in Rust.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallbackCopy {
    pub title_ok: String,
    pub body_ok: String,
    pub title_fail: String,
    pub body_fail: String,
    pub title_declined: String,
    pub body_declined: String,
}

impl CallbackCopy {
    /// Each text must be 1 to 200 characters without control characters (`ACC-031`).
    pub(crate) fn into_page(self) -> AppResult<CallbackPage> {
        for text in [
            &self.title_ok,
            &self.body_ok,
            &self.title_fail,
            &self.body_fail,
            &self.title_declined,
            &self.body_declined,
        ] {
            let count = text.trim().chars().count();
            if count == 0 || count > CALLBACK_TEXT_MAX_CHARS || text.chars().any(char::is_control) {
                return Err(invalid_input(format!(
                    "Each sign-in page text must be 1 to {CALLBACK_TEXT_MAX_CHARS} characters"
                )));
            }
        }
        Ok(CallbackPage {
            title_ok: self.title_ok,
            body_ok: self.body_ok,
            title_fail: self.title_fail,
            body_fail: self.body_fail,
            title_declined: self.title_declined,
            body_declined: self.body_declined,
        })
    }
}

/// A sign-in still in progress. Only its waiting phase can reopen browser authorization.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PendingSignIn {
    pub login_id: String,
    /// RFC 3339; the sign-in times out then.
    pub expires_at: String,
    pub can_open_authorization_page: bool,
}

/// What `noexp_sign_in_start` returns. Completion arrives as `account:sign_in` events.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SignInStarted {
    pub login_id: String,
    /// The gateway's authorize page. Its client id, challenge and state are not credentials.
    pub authorize_url: String,
    /// Whether the desktop opened the page in the system browser. The Web shell's page opens it.
    pub opened: bool,
    pub expires_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_follow_the_gateway_rule() {
        assert_eq!(
            validate_device_name("  Leon 的 MacBook Pro ").unwrap(),
            "Leon 的 MacBook Pro"
        );
        assert_eq!(
            validate_device_name(&"名".repeat(60)).unwrap(),
            "名".repeat(60)
        );
        for bad in [
            "",
            "   ",
            &"x".repeat(61),
            "tab\there",
            "rtl\u{202E}name",
            "zero\u{200B}width",
            "private\u{E000}",
            "line\u{2028}sep",
        ] {
            assert_eq!(
                validate_device_name(bad).unwrap_err().code(),
                "ACC-031",
                "{bad:?}"
            );
        }
    }
}

/// Local sign-out completed; false means the gateway revocation could not be confirmed.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SignOutResult {
    pub remote_revoked: bool,
}
