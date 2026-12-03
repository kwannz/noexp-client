// 职责：定义单系统钥匙串条目及其 `0600` 降级文件的分槽 JSON 文档（`GatewayDocument`）与按槽单调代际记录（`SlotRecord<T>`）。
// 边界与依赖：仅依赖 `kernel`、`chrono`、`serde`、`serde_json`、`base64` 与 `getrandom`，供 `crates/store/src/secrets.rs` 调用。
// 核心不变量/约束：各网关源槽位严格隔离；每次变更递增 `generation` 与单调 `updated_at_ms`；删除保留墓碑代际，合并绝不复活已吊销或已消费凭据；旧版无代际文档通过 `#[serde(default)]` 无缝兼容。

use std::sync::atomic::{AtomicI64, Ordering};

use chrono::Utc;
use kernel::{AppError, AppResult, ErrorClass, Secret};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const VERSION: u64 = 1;
const VERSION_FIELD: &str = "v";
const GATEWAYS: &str = "gateways";
const API_KEY: &str = "api_key";
const KEY_SOURCE: &str = "key_source";
const KEY_SOURCE_MANUAL: &str = "manual";
const KEY_SOURCE_APP: &str = "app";
const DEVICE_ID: &str = "device_id";
const OAUTH: &str = "oauth";
const CLIENT_ID: &str = "client_id";
const REFRESH_TOKEN: &str = "refresh_token";
const GENERATION: &str = "generation";
const UPDATED_AT_MS: &str = "updated_at_ms";
const UPDATED_AT_MS_CAMEL: &str = "updatedAtMs";
const BLIND_DEGRADED: &str = "blind_degraded";

static LAST_SLOT_TIMESTAMP_MS: AtomicI64 = AtomicI64::new(0);

fn next_monotonic_timestamp_ms(prev_ts: i64) -> i64 {
    let wall_ms = Utc::now().timestamp_millis().max(1);
    let mut current = LAST_SLOT_TIMESTAMP_MS.load(Ordering::SeqCst);
    loop {
        let candidate = wall_ms
            .max(current.saturating_add(1))
            .max(prev_ts.saturating_add(1));
        match LAST_SLOT_TIMESTAMP_MS.compare_exchange_weak(
            current,
            candidate,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => return candidate,
            Err(actual) => current = actual,
        }
    }
}

/// A gateway sign-in as kept in this build's slot. `Debug` shows the token as `[REDACTED]`.
#[derive(Debug, Clone)]
pub struct GatewaySignIn {
    pub client_id: String,
    pub refresh_token: Secret,
}

impl PartialEq for GatewaySignIn {
    fn eq(&self, other: &Self) -> bool {
        self.client_id == other.client_id
            && self.refresh_token.expose() == other.refresh_token.expose()
    }
}

impl Eq for GatewaySignIn {}

/// Per-slot versioned wrapper (`CE-04`). When `value` is `None` and `generation > 0`, the record
/// acts as a deletion/revocation tombstone so older snapshots cannot resurrect cleared credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRecord<T> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<T>,
    #[serde(default)]
    pub generation: u64,
    #[serde(default, alias = "updatedAtMs")]
    pub updated_at_ms: i64,
}

impl<T> Default for SlotRecord<T> {
    fn default() -> Self {
        Self {
            value: None,
            generation: 0,
            updated_at_ms: 0,
        }
    }
}

/// Typed view of the non-metadata fields inside one gateway origin's slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewaySlot {
    pub api_key: Option<String>,
    pub key_source: Option<String>,
    pub device_id: Option<String>,
    pub oauth: Option<GatewaySignIn>,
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

fn is_metadata_field(key: &str) -> bool {
    matches!(
        key,
        GENERATION | UPDATED_AT_MS | UPDATED_AT_MS_CAMEL | BLIND_DEGRADED
    )
}

fn read_slot_generation(fields: &Map<String, Value>) -> u64 {
    fields.get(GENERATION).and_then(Value::as_u64).unwrap_or(0)
}

fn read_slot_updated_at_ms(fields: &Map<String, Value>) -> i64 {
    fields
        .get(UPDATED_AT_MS)
        .or_else(|| fields.get(UPDATED_AT_MS_CAMEL))
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

fn read_blind_degraded(fields: &Map<String, Value>) -> bool {
    fields
        .get(BLIND_DEGRADED)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn slot_has_payload(fields: &Map<String, Value>) -> bool {
    fields.keys().any(|k| !is_metadata_field(k))
}

impl GatewayDocument {
    pub fn empty() -> Self {
        let mut root = Map::new();
        root.insert(VERSION_FIELD.into(), Value::from(VERSION));
        root.insert(GATEWAYS.into(), Value::Object(Map::new()));
        Self { root }
    }

    /// Parses an entry value. A value that is not a JSON object is a key saved before slots
    /// existed; it belongs to `legacy_origin` with `generation = 0, updated_at_ms = 0`.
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
            document.set_legacy_api_key(legacy_origin, trimmed);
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
            if fields.get(GENERATION).is_some_and(|g| g.as_u64().is_none()) {
                return Err(unreadable(format!(
                    "slot {origin} has an invalid generation"
                )));
            }
            if fields
                .get(UPDATED_AT_MS)
                .is_some_and(|ts| ts.as_i64().is_none())
                || fields
                    .get(UPDATED_AT_MS_CAMEL)
                    .is_some_and(|ts| ts.as_i64().is_none())
            {
                return Err(unreadable(format!(
                    "slot {origin} has an invalid timestamp"
                )));
            }
            if fields
                .get(BLIND_DEGRADED)
                .is_some_and(|flag| !flag.is_boolean())
            {
                return Err(unreadable(format!(
                    "slot {origin} has an invalid degraded marker"
                )));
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

    fn set_legacy_api_key(&mut self, origin: &str, key: &str) {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut fields = Map::new();
        fields.insert(API_KEY.into(), Value::from(trimmed));
        fields.insert(KEY_SOURCE.into(), Value::from(KEY_SOURCE_MANUAL));
        self.gateways_mut()
            .insert(origin.to_string(), Value::Object(fields));
    }

    fn bump_slot_metadata(fields: &mut Map<String, Value>, blind_degraded: bool) {
        let prev_gen = read_slot_generation(fields);
        let prev_ts = read_slot_updated_at_ms(fields);
        let next_gen = prev_gen.saturating_add(1);
        let next_ts = next_monotonic_timestamp_ms(prev_ts);
        fields.remove(UPDATED_AT_MS_CAMEL);
        fields.insert(GENERATION.into(), Value::from(next_gen));
        fields.insert(UPDATED_AT_MS.into(), Value::from(next_ts));
        if blind_degraded {
            fields.insert(BLIND_DEGRADED.into(), Value::from(true));
        } else {
            fields.remove(BLIND_DEGRADED);
        }
    }

    /// Marks `origin`'s slot as written while the OS keychain was read-locked (unobservable base).
    pub fn mark_blind_degraded(&mut self, origin: &str) {
        if let Some(Value::Object(fields)) = self.gateways_mut().get_mut(origin) {
            fields.insert(BLIND_DEGRADED.into(), Value::from(true));
        }
    }

    /// Returns the typed `SlotRecord<GatewaySlot>` for `origin`, or `None` if absent.
    pub fn slot_record(&self, origin: &str) -> Option<SlotRecord<GatewaySlot>> {
        let Value::Object(fields) = self.gateways().get(origin)? else {
            return None;
        };
        let generation = read_slot_generation(fields);
        let updated_at_ms = read_slot_updated_at_ms(fields);
        let has_payload = slot_has_payload(fields);
        if !has_payload && generation == 0 && updated_at_ms == 0 {
            return None;
        }
        let value = has_payload.then(|| GatewaySlot {
            api_key: self.api_key(origin),
            key_source: self.key_source(origin),
            device_id: self.device_id(origin),
            oauth: self.sign_in(origin),
        });
        Some(SlotRecord {
            value,
            generation,
            updated_at_ms,
        })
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

    /// Sets (marked as manual) or clears the key in `origin`'s slot, advancing its generation.
    pub fn set_api_key(&mut self, origin: &str, key: Option<&str>) {
        self.set_api_key_with_tombstone(origin, key, false);
    }

    pub(crate) fn set_api_key_with_tombstone(
        &mut self,
        origin: &str,
        key: Option<&str>,
        force_tombstone: bool,
    ) {
        let gateways = self.gateways_mut();
        match key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(key) => {
                let slot = gateways
                    .entry(origin.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(fields) = slot {
                    fields.insert(API_KEY.into(), Value::from(key));
                    fields.insert(KEY_SOURCE.into(), Value::from(KEY_SOURCE_MANUAL));
                    Self::bump_slot_metadata(fields, false);
                }
            }
            None => {
                if !gateways.contains_key(origin) && !force_tombstone {
                    return;
                }
                let slot = gateways
                    .entry(origin.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(fields) = slot {
                    fields.remove(API_KEY);
                    fields.remove(KEY_SOURCE);
                    Self::bump_slot_metadata(fields, false);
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
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return;
        }
        let slot = self
            .gateways_mut()
            .entry(origin.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(fields) = slot {
            fields.insert(API_KEY.into(), Value::from(trimmed));
            fields.insert(KEY_SOURCE.into(), Value::from(KEY_SOURCE_APP));
            Self::bump_slot_metadata(fields, false);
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
            if !fields.contains_key(DEVICE_ID) {
                fields.insert(DEVICE_ID.to_string(), Value::from(candidate));
                Self::bump_slot_metadata(fields, false);
            }
        }
    }

    pub fn clear_account(&mut self, origin: &str, clear_app_key: bool) {
        self.clear_account_with_tombstone(origin, clear_app_key, false);
    }

    pub(crate) fn clear_account_with_tombstone(
        &mut self,
        origin: &str,
        clear_app_key: bool,
        force_tombstone: bool,
    ) {
        let is_app_key = self.key_source(origin).as_deref() == Some(KEY_SOURCE_APP);
        let gateways = self.gateways_mut();
        if !gateways.contains_key(origin) && !force_tombstone {
            return;
        }
        let slot = gateways
            .entry(origin.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(fields) = slot {
            fields.remove(OAUTH);
            if clear_app_key && is_app_key {
                fields.remove(API_KEY);
                fields.remove(KEY_SOURCE);
            }
            Self::bump_slot_metadata(fields, false);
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

    /// Sets or clears the sign-in in `origin`'s slot, keeping its key and advancing generation.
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
                    Self::bump_slot_metadata(fields, false);
                }
            }
            None => {
                if let Some(Value::Object(fields)) = gateways.get_mut(origin) {
                    fields.remove(OAUTH);
                    Self::bump_slot_metadata(fields, false);
                }
            }
        }
    }

    /// Merges `own_origin`'s slot from `fallback` (or cached snapshot) into `self`, strictly
    /// preserving the newer generation per slot and never resurrecting revoked/consumed tokens.
    /// Other gateway slots in `fallback` are ignored so another build's slot is never polluted.
    pub fn absorb_fallback(&mut self, fallback: &GatewayDocument, own_origin: &str) {
        self.merge_slot_from(fallback, own_origin, true);
    }

    pub(crate) fn merge_slot_from(
        &mut self,
        other: &GatewayDocument,
        own_origin: &str,
        other_is_fallback_file: bool,
    ) {
        let lhs = self
            .gateways()
            .get(own_origin)
            .and_then(Value::as_object)
            .cloned();
        let rhs = other
            .gateways()
            .get(own_origin)
            .and_then(Value::as_object)
            .cloned();

        match (lhs, rhs) {
            (None, None) => {}
            (None, Some(mut rhs_fields)) => {
                rhs_fields.remove(BLIND_DEGRADED);
                self.gateways_mut()
                    .insert(own_origin.to_string(), Value::Object(rhs_fields));
            }
            (Some(lhs_fields), None) => {
                let lhs_gen = read_slot_generation(&lhs_fields);
                let lhs_ts = read_slot_updated_at_ms(&lhs_fields);
                // Legacy v0.1.0 compatibility: an empty `{"v":1,"gateways":{}}` fallback file
                // clears a pre-generation `(0, 0)` keychain slot, never a versioned `gen >= 1` slot.
                if other_is_fallback_file && lhs_gen == 0 && lhs_ts == 0 {
                    self.gateways_mut().remove(own_origin);
                }
            }
            (Some(mut lhs_fields), Some(mut rhs_fields)) => {
                let lhs_gen = read_slot_generation(&lhs_fields);
                let lhs_ts = read_slot_updated_at_ms(&lhs_fields);
                let rhs_gen = read_slot_generation(&rhs_fields);
                let rhs_ts = read_slot_updated_at_ms(&rhs_fields);
                let lhs_blind = read_blind_degraded(&lhs_fields);
                let rhs_blind = read_blind_degraded(&rhs_fields);

                let rhs_wins = if rhs_blind && !lhs_blind && rhs_ts > lhs_ts {
                    true
                } else if lhs_blind && !rhs_blind && lhs_ts > rhs_ts {
                    false
                } else {
                    match (rhs_gen, rhs_ts).cmp(&(lhs_gen, lhs_ts)) {
                        std::cmp::Ordering::Greater => true,
                        std::cmp::Ordering::Less => false,
                        std::cmp::Ordering::Equal => {
                            let lhs_tombstone = !slot_has_payload(&lhs_fields);
                            let rhs_tombstone = !slot_has_payload(&rhs_fields);
                            if rhs_tombstone && !lhs_tombstone {
                                true
                            } else if lhs_tombstone && !rhs_tombstone {
                                false
                            } else {
                                other_is_fallback_file
                            }
                        }
                    }
                };

                let (mut winner, loser, win_gen, lose_gen, win_ts, lose_ts) = if rhs_wins {
                    (rhs_fields, lhs_fields, rhs_gen, lhs_gen, rhs_ts, lhs_ts)
                } else {
                    lhs_fields.remove(BLIND_DEGRADED);
                    rhs_fields.remove(BLIND_DEGRADED);
                    (lhs_fields, rhs_fields, lhs_gen, rhs_gen, lhs_ts, rhs_ts)
                };

                winner.remove(BLIND_DEGRADED);
                winner.remove(UPDATED_AT_MS_CAMEL);

                // Preserve non-secret installation `device_id` if winner has active fields without one.
                if slot_has_payload(&winner) && !winner.contains_key(DEVICE_ID) {
                    if let Some(dev_id) = loser.get(DEVICE_ID).cloned() {
                        winner.insert(DEVICE_ID.into(), dev_id);
                    }
                }

                // Ensure merged generation never regresses below either input (e.g. after blind-degraded rebase).
                if win_gen < lose_gen {
                    let rebased_gen = lose_gen.saturating_add(1);
                    let rebased_ts = next_monotonic_timestamp_ms(win_ts.max(lose_ts));
                    winner.insert(GENERATION.into(), Value::from(rebased_gen));
                    winner.insert(UPDATED_AT_MS.into(), Value::from(rebased_ts));
                }

                self.gateways_mut()
                    .insert(own_origin.to_string(), Value::Object(winner));
            }
        }
    }

    /// A document holding just `origin`'s slot: what a build may keep in its own fallback file.
    pub fn only_slot(&self, origin: &str) -> GatewayDocument {
        let mut document = Self::empty();
        if let Some(slot) = self.gateways().get(origin) {
            document
                .gateways_mut()
                .insert(origin.to_string(), slot.clone());
        }
        document
    }

    /// True when nothing worth keeping is left (neither credentials nor tombstones).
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
