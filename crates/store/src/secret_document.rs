//! The value of the single keychain entry (`ai.noexp.workspace` / `gateway_api_key`) and of its
//! own `0600` fallback file: one document with a slot per gateway origin (ADR-016).
//!
//! ```json
//! {"v":1,"gateways":{"https://ai.noexp.net":{"api_key":"sk-...","key_source":"manual",
//!   "oauth":{"client_id":"...","refresh_token":"app_rt_..."}},"https://pro.noexp.net":{...}}}
//! ```
//!
//! A build reads and writes only the slot named by `kernel::GATEWAY_ORIGIN`, so the official
//! key is never sent to the gray gateway and the reverse. Slots and fields this version does not
//! know are kept untouched when the document is rewritten.
use kernel::{AppError, AppResult, ErrorClass, Secret};
use serde_json::{Map, Value};

const VERSION: u64 = 1;
const VERSION_FIELD: &str = "v";
const GATEWAYS: &str = "gateways";
const API_KEY: &str = "api_key";
/// Where the slot's key came from; it is set and cleared together with `api_key`.
const KEY_SOURCE: &str = "key_source";
/// Typed into settings by the user (every key saved so far, including pre-slot values).
const KEY_SOURCE_MANUAL: &str = "manual";
const KEY_SOURCE_APP: &str = "app";
const DEVICE_ID: &str = "device_id";

/// The NOEXP account sign-in of the slot's gateway (ACCT-SIGNIN-01): the OAuth public client
/// registered for it and the refresh token. Access tokens are never stored.
const OAUTH: &str = "oauth";
const CLIENT_ID: &str = "client_id";
const REFRESH_TOKEN: &str = "refresh_token";

/// A gateway sign-in as kept in this build's slot. `Debug` shows the token as `[REDACTED]`.
#[derive(Debug, Clone)]
pub struct GatewaySignIn {
    pub client_id: String,
    pub refresh_token: Secret,
}

/// Written by a newer noexp: left as is, never overwritten.
pub(crate) const NEWER_DOCUMENT_CODE: &str = "STO-025";
/// Starts like a document but cannot be read as one: left as is, never overwritten.
pub(crate) const UNREADABLE_DOCUMENT_CODE: &str = "STO-026";

#[derive(Clone, PartialEq)]
pub(crate) struct GatewayDocument {
    root: Map<String, Value>,
}

/// Shows which slots exist, never what is in them.
impl std::fmt::Debug for GatewayDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayDocument")
            .field("slots", &self.gateways().keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// A parsed entry value and whether it was in the pre-slot format and should be written back.
pub(crate) struct Decoded {
    pub document: GatewayDocument,
    pub legacy: bool,
}

fn unreadable(detail: impl Into<String>) -> AppError {
    AppError::coded(
        UNREADABLE_DOCUMENT_CODE,
        ErrorClass::UserFixable,
        format!(
            "The saved NOEXP key entry cannot be read and was left unchanged: {}",
            detail.into()
        ),
    )
}

fn valid_device_id(id: &str) -> bool {
    (16..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn new_device_id() -> AppResult<String> {
    use base64::Engine;
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| AppError::Internal("The system random source is unavailable".into()))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

impl GatewayDocument {
    pub fn empty() -> Self {
        let mut root = Map::new();
        root.insert(VERSION_FIELD.into(), Value::from(VERSION));
        root.insert(GATEWAYS.into(), Value::Object(Map::new()));
        Self { root }
    }

    /// Parses an entry value. A value that is not a JSON object is a key saved before slots
    /// existed; it belongs to `legacy_origin` (the official gateway for the keychain entry, this
    /// build's gateway for its own fallback file, which lives in its own data directory).
    pub fn parse(raw: &str, legacy_origin: &str) -> AppResult<Decoded> {
        let trimmed = raw.trim();
        let mut document = Self::empty();
        if trimmed.is_empty() {
            return Ok(Decoded {
                document,
                legacy: false,
            });
        }
        if !trimmed.starts_with('{') {
            document.set_api_key(legacy_origin, Some(trimmed));
            return Ok(Decoded {
                document,
                legacy: true,
            });
        }
        let Value::Object(root) =
            serde_json::from_str::<Value>(trimmed).map_err(|e| unreadable(e.to_string()))?
        else {
            return Err(unreadable("not a JSON object"));
        };
        match root.get(VERSION_FIELD).and_then(Value::as_u64) {
            Some(VERSION) => {}
            Some(newer) if newer > VERSION => {
                return Err(AppError::coded(
                    NEWER_DOCUMENT_CODE,
                    ErrorClass::UserFixable,
                    format!(
                        "The saved NOEXP key entry was written by a newer noexp (format {newer}) and was left unchanged; update noexp"
                    ),
                ))
            }
            _ => return Err(unreadable("missing or invalid format version")),
        }
        let Some(Value::Object(gateways)) = root.get(GATEWAYS) else {
            return Err(unreadable("missing gateway slots"));
        };
        for (origin, slot) in gateways {
            let Value::Object(fields) = slot else {
                return Err(unreadable(format!("slot {origin} is not an object")));
            };
            if fields.get(API_KEY).is_some_and(|key| !key.is_string()) {
                return Err(unreadable(format!("slot {origin} has a non-text key")));
            }
            if fields.get(KEY_SOURCE).is_some_and(|src| !src.is_string()) {
                return Err(unreadable(format!(
                    "slot {origin} has a non-text key source"
                )));
            }
            if fields
                .get(DEVICE_ID)
                .is_some_and(|id| !id.as_str().is_some_and(valid_device_id))
            {
                return Err(unreadable(format!(
                    "slot {origin} has an invalid device identity"
                )));
            }
            if let Some(oauth) = fields.get(OAUTH) {
                let text = |name| oauth.get(name).and_then(Value::as_str).is_some();
                if !oauth.is_object() || !text(CLIENT_ID) || !text(REFRESH_TOKEN) {
                    return Err(unreadable(format!(
                        "slot {origin} has an unreadable sign-in"
                    )));
                }
            }
        }
        Ok(Decoded {
            document: Self { root },
            legacy: false,
        })
    }

    fn gateways(&self) -> &Map<String, Value> {
        match self.root.get(GATEWAYS) {
            Some(Value::Object(map)) => map,
            _ => unreachable!("a GatewayDocument always holds a gateways object"),
        }
    }

    fn gateways_mut(&mut self) -> &mut Map<String, Value> {
        match self.root.get_mut(GATEWAYS) {
            Some(Value::Object(map)) => map,
            _ => unreachable!("a GatewayDocument always holds a gateways object"),
        }
    }

    pub fn api_key(&self, origin: &str) -> Option<String> {
        self.gateways()
            .get(origin)
            .and_then(|slot| slot.get(API_KEY))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_string)
    }

    /// Sets (marked as typed in by the user) or clears the key in `origin`'s slot; a slot left
    /// with no fields is removed.
    pub fn set_api_key(&mut self, origin: &str, key: Option<&str>) {
        let gateways = self.gateways_mut();
        match key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(key) => {
                let slot = gateways
                    .entry(origin.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(fields) = slot {
                    fields.insert(API_KEY.into(), Value::from(key));
                    fields.insert(KEY_SOURCE.into(), Value::from(KEY_SOURCE_MANUAL));
                }
            }
            None => {
                let now_empty = match gateways.get_mut(origin) {
                    Some(Value::Object(fields)) => {
                        fields.remove(API_KEY);
                        fields.remove(KEY_SOURCE);
                        fields.is_empty()
                    }
                    _ => false,
                };
                if now_empty {
                    gateways.remove(origin);
                }
            }
        }
    }

    pub fn key_source(&self, origin: &str) -> Option<String> {
        self.gateways()
            .get(origin)?
            .get(KEY_SOURCE)?
            .as_str()
            .map(str::to_string)
    }

    pub fn set_app_key(&mut self, origin: &str, key: &str) {
        self.set_api_key(origin, Some(key));
        if let Some(Value::Object(slot)) = self.gateways_mut().get_mut(origin) {
            slot.insert(KEY_SOURCE.into(), Value::from(KEY_SOURCE_APP));
        }
    }

    pub fn device_id(&self, origin: &str) -> Option<String> {
        self.gateways()
            .get(origin)?
            .get(DEVICE_ID)?
            .as_str()
            .map(str::to_string)
    }

    /// Never replaces an identity that was already saved, including one written concurrently.
    pub fn ensure_device_id(&mut self, origin: &str, candidate: &str) {
        let slot = self
            .gateways_mut()
            .entry(origin.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(fields) = slot {
            fields
                .entry(DEVICE_ID.to_string())
                .or_insert_with(|| Value::from(candidate));
        }
    }

    pub fn clear_account(&mut self, origin: &str, clear_app_key: bool) {
        self.set_sign_in(origin, None);
        if clear_app_key && self.key_source(origin).as_deref() == Some(KEY_SOURCE_APP) {
            self.set_api_key(origin, None);
        }
    }

    pub fn sign_in(&self, origin: &str) -> Option<GatewaySignIn> {
        let oauth = self.gateways().get(origin)?.get(OAUTH)?;
        let text = |name| oauth.get(name).and_then(Value::as_str).map(str::to_string);
        Some(GatewaySignIn {
            client_id: text(CLIENT_ID)?,
            refresh_token: Secret::new(text(REFRESH_TOKEN)?),
        })
    }

    /// Sets or clears the sign-in in `origin`'s slot, keeping its key; a slot left with no
    /// fields is removed.
    pub fn set_sign_in(&mut self, origin: &str, sign_in: Option<&GatewaySignIn>) {
        let gateways = self.gateways_mut();
        match sign_in {
            Some(sign_in) => {
                let slot = gateways
                    .entry(origin.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(fields) = slot {
                    let mut oauth = Map::new();
                    oauth.insert(CLIENT_ID.into(), Value::from(sign_in.client_id.as_str()));
                    oauth.insert(
                        REFRESH_TOKEN.into(),
                        Value::from(sign_in.refresh_token.expose()),
                    );
                    fields.insert(OAUTH.into(), Value::Object(oauth));
                }
            }
            None => {
                let now_empty = match gateways.get_mut(origin) {
                    Some(Value::Object(fields)) => {
                        fields.remove(OAUTH);
                        fields.is_empty()
                    }
                    _ => false,
                };
                if now_empty {
                    gateways.remove(origin);
                }
            }
        }
    }

    /// Folds in the fallback file left by a run whose keychain write failed. That file holds
    /// only `own_origin`'s slot (a document without it is a deletion that could not reach the
    /// keychain) and was written after the keychain value, so it decides that slot, including
    /// its absence. Other slots in a fallback file written by an older version are ignored: they
    /// may be copies of keys the other build has since deleted.
    pub fn absorb_fallback(&mut self, fallback: &GatewayDocument, own_origin: &str) {
        let own = fallback.gateways().get(own_origin).cloned();
        let gateways = self.gateways_mut();
        match own {
            Some(slot) => {
                gateways.insert(own_origin.to_string(), slot);
            }
            None => {
                gateways.remove(own_origin);
            }
        }
    }

    /// A document holding just `origin`'s slot: what a build may keep in its own fallback file,
    /// which lives in that build's data directory and never carries another build's key.
    pub fn only_slot(&self, origin: &str) -> GatewayDocument {
        let mut document = Self::empty();
        if let Some(slot) = self.gateways().get(origin) {
            document
                .gateways_mut()
                .insert(origin.to_string(), slot.clone());
        }
        document
    }

    /// True when nothing worth keeping is left, so the entry itself can be removed.
    pub fn is_empty(&self) -> bool {
        self.gateways().is_empty()
            && self
                .root
                .keys()
                .all(|k| k == VERSION_FIELD || k == GATEWAYS)
    }

    pub fn encode(&self) -> String {
        Value::Object(self.root.clone()).to_string()
    }
}

#[cfg(test)]
#[path = "secret_document_tests.rs"]
mod tests;
