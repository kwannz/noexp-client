//! 职责：管理应用单系统钥匙串条目（`ai.noexp.workspace`/`gateway_api_key`）、`0600` 降级文件与内存后端，内聚分槽文档与单调代际合并（`CE-04`）。
//! 边界与依赖：位于 `crates/store`；仅依赖 `keyring`、`kernel`、`chrono`、`serde`、`serde_json`、`base64` 与 `getrandom`。
//! 核心不变量/约束：单进程最多读取真实系统钥匙串主条目 1 次（测试模式 0 次）；按槽单调递增 `generation` 与 `updated_at_ms`，盲写降级对账自动变基，删除墓碑永不复活已吊销凭据。

#![allow(unexpected_cfgs)]

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use kernel::{AppError, AppResult, ErrorClass, Secret, GATEWAY_ORIGIN, OFFICIAL_GATEWAY_ORIGIN};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const KEYRING_SERVICE: &str = "ai.noexp.workspace";
pub const DEFAULT_KEYRING_ACCOUNT: &str = "gateway_api_key";
pub const FALLBACK_SECRET_FILE_NAME: &str = ".noexp_secret";
pub(crate) const NEWER_DOCUMENT_CODE: &str = "STO-025";
pub(crate) const UNREADABLE_DOCUMENT_CODE: &str = "STO-026";
const VERSION: u64 = 1;
const KEY_SOURCE_MANUAL: &str = "manual";
const KEY_SOURCE_APP: &str = "app";

static OS_KEYCHAIN_MAIN_READS: AtomicUsize = AtomicUsize::new(0);
static LAST_SLOT_TIMESTAMP_MS: AtomicI64 = AtomicI64::new(0);

type Doc = GatewayDocument;
type Kp = dyn KeyringProvider;
type St = StoreState;

fn is_zero<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn next_monotonic_ts(prev_ts: i64) -> i64 {
    let wall = Utc::now().timestamp_millis().max(1);
    let mut cur = LAST_SLOT_TIMESTAMP_MS.load(SeqCst);
    loop {
        let next = wall.max(cur + 1).max(prev_ts.saturating_add(1));
        match LAST_SLOT_TIMESTAMP_MS.compare_exchange_weak(cur, next, SeqCst, SeqCst) {
            Ok(_) => return next,
            Err(actual) => cur = actual,
        }
    }
}
fn user_err(code: &str, msg: impl Into<String>) -> AppError {
    AppError::coded(code, ErrorClass::UserFixable, msg)
}
fn bad_doc(d: impl std::fmt::Display) -> AppError {
    let msg = format!("Unreadable key entry: {d}");
    user_err(UNREADABLE_DOCUMENT_CODE, msg)
}
fn io_err(code: &'static str, verb: &str, path: &Path, err: std::io::Error) -> AppError {
    let msg = format!("Failed to {verb} secret file '{}'", path.display());
    user_err(code, msg).with_cause(err.to_string())
}
fn rm_if_exists(path: &Path) -> AppResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err("STO-014", "remove", path, e)),
    }
}
#[allow(unreachable_code)]
fn raw_entry_bug() -> AppError {
    kernel::bug!("STO-027", "run=none conversation=none: raw secret misuse")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SecretLastOp {
    #[default]
    NotYetAccessed,
    Succeeded {
        op: String,
        backend: String,
    },
    Failed {
        op: String,
        error_code: String,
        detail: String,
    },
}

#[derive(Debug, Clone)]
pub struct GatewaySignIn {
    pub client_id: String,
    pub refresh_token: Secret,
}

impl PartialEq for GatewaySignIn {
    fn eq(&self, o: &Self) -> bool {
        self.client_id == o.client_id && self.refresh_token.expose() == o.refresh_token.expose()
    }
}
impl Eq for GatewaySignIn {}

/// Per-slot versioned wrapper (`CE-04`). `value == None && generation > 0` is a deletion tombstone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRecord<T> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<T>,
    #[serde(default)]
    pub generation: u64,
    #[serde(default, alias = "updatedAtMs")]
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewaySlot {
    pub api_key: Option<String>,
    pub key_source: Option<String>,
    pub device_id: Option<String>,
    pub oauth: Option<GatewaySignIn>,
}

pub trait KeyringProvider: Send + Sync {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String>;
    fn get_password_before_write(&self, s: &str, a: &str) -> Result<Option<String>, String> {
        self.get_password(s, a)
    }
    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String>;
    fn delete_password(&self, service: &str, account: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretBackendMode {
    OsKeychain,
    File,
    TestBlockedOsKeychain,
}

impl SecretBackendMode {
    pub fn from_entrypoint_env() -> AppResult<Self> {
        let test_mode = kernel::env::TEST_MODE.get()? || cfg!(test);
        Ok(match kernel::env::SECRET_BACKEND.get()? {
            Some("file") => Self::File,
            _ if test_mode => Self::TestBlockedOsKeychain,
            _ => Self::OsKeychain,
        })
    }
    pub fn from_non_entrypoint_env() -> AppResult<Self> {
        kernel::env::TEST_MODE.get()?;
        Ok(match kernel::env::SECRET_BACKEND.get()? {
            Some("os") => Self::TestBlockedOsKeychain,
            _ => Self::File,
        })
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct StoredOAuth {
    client_id: String,
    refresh_token: String,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct StoredSlot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oauth: Option<StoredOAuth>,
    #[serde(default, skip_serializing_if = "is_zero")]
    generation: u64,
    #[serde(default, alias = "updatedAtMs", skip_serializing_if = "is_zero")]
    updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    blind_degraded: bool,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl StoredSlot {
    fn has_payload(&self) -> bool {
        let any_field = self.api_key.is_some()
            || self.key_source.is_some()
            || self.device_id.is_some()
            || self.oauth.is_some();
        any_field || !self.extra.is_empty()
    }
    fn bump(&mut self, blind: bool) {
        self.generation = self.generation.saturating_add(1);
        self.updated_at_ms = next_monotonic_ts(self.updated_at_ms);
        self.blind_degraded = blind;
    }
    fn sign_in(&self) -> Option<GatewaySignIn> {
        self.oauth.as_ref().map(|o| GatewaySignIn {
            client_id: o.client_id.clone(),
            refresh_token: Secret::new(o.refresh_token.clone()),
        })
    }
    fn merge_meta(&self) -> SlotMergeMeta {
        SlotMergeMeta {
            generation: self.generation,
            updated_at_ms: self.updated_at_ms,
            has_payload: self.has_payload(),
            has_device_id: self.device_id.is_some(),
            blind_degraded: self.blind_degraded,
        }
    }
}

/// Pure scalar metadata of a `StoredSlot` extracted for formal `CE-04` generation-merge proofs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlotMergeMeta {
    pub(crate) generation: u64,
    pub(crate) updated_at_ms: i64,
    pub(crate) has_payload: bool,
    pub(crate) has_device_id: bool,
    pub(crate) blind_degraded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlotMergeOutcome {
    pub(crate) rhs_wins: bool,
    pub(crate) generation: u64,
    pub(crate) rebased_generation: bool,
    pub(crate) inherit_loser_device_id: bool,
}

/// Pure synchronous `CE-04` slot merge core: monotonic generation wins, tombstones defeat equal-gen
/// live values, and blind degraded writes newer in wall-clock rebase strictly above the loser's gen.
pub(crate) fn merge_slot_meta_core(
    l: SlotMergeMeta,
    r: SlotMergeMeta,
    from_fb: bool,
) -> SlotMergeOutcome {
    let rhs_wins = match (l.blind_degraded, r.blind_degraded) {
        (false, true) if r.updated_at_ms > l.updated_at_ms => true,
        (true, false) if l.updated_at_ms > r.updated_at_ms => false,
        _ => match (r.generation, r.updated_at_ms).cmp(&(l.generation, l.updated_at_ms)) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal if l.has_payload != r.has_payload => !r.has_payload,
            Ordering::Equal => from_fb,
        },
    };
    let (win, lose) = if rhs_wins { (r, l) } else { (l, r) };
    let rebased_generation = win.generation < lose.generation;
    SlotMergeOutcome {
        rhs_wins,
        generation: if rebased_generation {
            lose.generation.saturating_add(1)
        } else {
            win.generation
        },
        rebased_generation,
        inherit_loser_device_id: win.has_payload && !win.has_device_id && lose.has_device_id,
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct GatewayDocument {
    v: u64,
    gateways: BTreeMap<String, StoredSlot>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl std::fmt::Debug for GatewayDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GatewayDocument({:?})", self.gateways.keys())
    }
}

impl GatewayDocument {
    pub fn empty() -> Self {
        Self {
            v: VERSION,
            ..Self::default()
        }
    }
    fn slot_mut(&mut self, origin: &str) -> &mut StoredSlot {
        self.gateways.entry(origin.into()).or_default()
    }
    pub fn parse(raw: &str, leg: &str) -> AppResult<(Self, bool)> {
        let trimmed = raw.trim();
        let mut doc = Self::empty();
        if trimmed.is_empty() {
            return Ok((doc, false));
        }
        if !trimmed.starts_with('{') {
            let s = doc.slot_mut(leg);
            (s.api_key, s.key_source) = (Some(trimmed.into()), Some(KEY_SOURCE_MANUAL.into()));
            return Ok((doc, true));
        }
        let obj = serde_json::from_str::<Value>(trimmed).map_err(bad_doc)?;
        match obj.get("v").and_then(Value::as_u64) {
            Some(VERSION) => {}
            Some(v) if v > VERSION => {
                let msg = format!("Saved key entry uses newer format {v}");
                return Err(user_err(NEWER_DOCUMENT_CODE, msg));
            }
            _ => return Err(bad_doc("missing or invalid format version")),
        }
        let doc: Self = serde_json::from_value(obj).map_err(bad_doc)?;
        for (origin, s) in &doc.gateways {
            let valid = s.device_id.as_deref().is_none_or(|id| {
                (16..=64).contains(&id.len())
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            });
            if !valid {
                return Err(bad_doc(format!("slot {origin} has invalid device_id")));
            }
        }
        Ok((doc, false))
    }
    pub fn slot_record(&self, origin: &str) -> Option<SlotRecord<GatewaySlot>> {
        let s = self.gateways.get(origin)?;
        let has = s.has_payload();
        if !has && (s.generation, s.updated_at_ms) == (0, 0) {
            return None;
        }
        Some(SlotRecord {
            value: has.then(|| GatewaySlot {
                api_key: self.api_key(origin),
                key_source: s.key_source.clone(),
                device_id: s.device_id.clone(),
                oauth: s.sign_in(),
            }),
            generation: s.generation,
            updated_at_ms: s.updated_at_ms,
        })
    }
    pub fn api_key(&self, origin: &str) -> Option<String> {
        let k = self.gateways.get(origin)?.api_key.as_deref()?.trim();
        (!k.is_empty()).then(|| k.to_string())
    }
    pub(crate) fn merge_slot_from(&mut self, other: &Doc, own: &str, from_fb: bool) {
        let Some(mut rhs) = other.gateways.get(own).cloned() else {
            let unver = self
                .gateways
                .get(own)
                .is_some_and(|l| (l.generation, l.updated_at_ms) == (0, 0));
            if from_fb && unver {
                self.gateways.remove(own);
            }
            return;
        };
        let Some(mut lhs) = self.gateways.get(own).cloned() else {
            rhs.blind_degraded = false;
            self.gateways.insert(own.into(), rhs);
            return;
        };
        let plan = merge_slot_meta_core(lhs.merge_meta(), rhs.merge_meta(), from_fb);
        (lhs.blind_degraded, rhs.blind_degraded) = (false, false);
        let (mut win, lose) = if plan.rhs_wins {
            (rhs, lhs)
        } else {
            (lhs, rhs)
        };
        if plan.inherit_loser_device_id {
            win.device_id = lose.device_id;
        }
        if plan.rebased_generation {
            win.generation = plan.generation;
            win.updated_at_ms = next_monotonic_ts(win.updated_at_ms.max(lose.updated_at_ms));
        }
        self.gateways.insert(own.into(), win);
    }
    pub fn only_slot(&self, origin: &str) -> Doc {
        let mut d = Self::empty();
        if let Some(s) = self.gateways.get(origin) {
            d.gateways.insert(origin.into(), s.clone());
        }
        d
    }
    pub fn is_empty(&self) -> bool {
        self.gateways.is_empty() && self.extra.is_empty()
    }
    pub fn encode(&self) -> String {
        serde_json::to_value(self).expect("doc").to_string()
    }
}

#[derive(Clone, Copy)]
enum SlotChange<'a> {
    Key(Option<&'a str>),
    SignIn(&'a GatewaySignIn),
    DeviceId(&'a str),
    AppKey(&'a str),
    ClearAccount(bool),
}

impl SlotChange<'_> {
    fn apply(self, doc: &mut Doc, origin: &str, blind: bool) {
        let cur = doc.gateways.get(origin);
        let is_app = cur.and_then(|s| s.key_source.as_deref()) == Some(KEY_SOURCE_APP);
        let can_clear = cur.is_some() || blind;
        match self {
            Self::Key(Some(k)) | Self::AppKey(k) if !k.trim().is_empty() => {
                let src = match self {
                    Self::AppKey(_) => KEY_SOURCE_APP,
                    _ => KEY_SOURCE_MANUAL,
                };
                let s = doc.slot_mut(origin);
                (s.api_key, s.key_source) = (Some(k.trim().into()), Some(src.into()));
                s.bump(blind);
            }
            Self::Key(_) if can_clear => {
                let s = doc.slot_mut(origin);
                (s.api_key, s.key_source) = (None, None);
                s.bump(blind);
            }
            Self::SignIn(si) => {
                let s = doc.slot_mut(origin);
                s.oauth = Some(StoredOAuth {
                    client_id: si.client_id.clone(),
                    refresh_token: si.refresh_token.expose().into(),
                    extra: Map::new(),
                });
                s.bump(blind);
            }
            Self::DeviceId(id) => {
                let s = doc.slot_mut(origin);
                if s.device_id.is_none() {
                    s.device_id = Some(id.into());
                    s.bump(blind);
                } else if blind {
                    s.blind_degraded = true;
                }
            }
            Self::ClearAccount(clear_app) if can_clear => {
                let s = doc.slot_mut(origin);
                s.oauth = None;
                if clear_app && is_app {
                    (s.api_key, s.key_source) = (None, None);
                }
                s.bump(blind);
            }
            _ => {}
        }
    }
}

enum SecretProvider {
    Keyring(Arc<Kp>),
    File,
    RawFile,
    Memory,
}

#[derive(Debug, Clone, Default)]
enum SecretCache {
    #[default]
    Unloaded,
    Raw(Option<Secret>),
    Doc(Doc),
    Unreadable(String, String),
}

#[derive(Default)]
struct StoreState {
    cache: SecretCache,
    last_op: SecretLastOp,
    degraded: bool,
    observed: bool,
    reads: usize,
}

impl StoreState {
    fn ok(&mut self, op: &str, be: &str) {
        let (op, backend) = (op.into(), be.into());
        self.last_op = SecretLastOp::Succeeded { op, backend };
    }
    fn fail_raw(&mut self, op: &str, code: &str, detail: String) {
        let (op, error_code) = (op.into(), code.into());
        self.last_op = SecretLastOp::Failed {
            op,
            error_code,
            detail,
        };
    }
    fn fail(&mut self, op: &str, err: &AppError) {
        if matches!(err.code(), NEWER_DOCUMENT_CODE | UNREADABLE_DOCUMENT_CODE) {
            self.cache = SecretCache::Unreadable(err.code().into(), err.detail().into());
        }
        self.fail_raw(op, err.code(), err.to_string());
    }
    fn degrade(&mut self, fb: &Path, op: &str, detail: String) {
        self.degraded = true;
        tracing::warn!(code = "STO-010", fallback = %fb.display(), "{detail}");
        self.fail_raw(op, "STO-010", detail);
    }
    fn parse_doc(&mut self, raw: &str, leg: &str, src: &str) -> AppResult<(Doc, bool)> {
        Doc::parse(raw, leg).inspect_err(|err| {
            tracing::error!(code = %err.code(), source = src, "{err}");
            self.fail("read", err);
        })
    }
    fn finish<T>(&mut self, op: &str, be: &str, res: AppResult<T>) -> AppResult<T> {
        res.inspect(|_| self.ok(op, be))
            .inspect_err(|e| self.fail(op, e))
    }
}

struct OsKeyringProvider {
    test_mode: bool,
}

impl OsKeyringProvider {
    fn entry(&self, s: &str, a: &str) -> Result<keyring::Entry, String> {
        assert!(
            !self.test_mode,
            "STO-016 run=none conversation=none: test configuration reached the OS keychain"
        );
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_none_or(|v| v.is_empty())
            && std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty())
        {
            return Err("Headless Linux session without DISPLAY/WAYLAND_DISPLAY".into());
        }
        keyring::Entry::new(s, a).map_err(|e| e.to_string())
    }
    fn read_pw(&self, s: &str, a: &str, count_main: bool) -> Result<Option<String>, String> {
        let entry = self.entry(s, a)?;
        if count_main && (s, a) == (KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT) {
            let n = OS_KEYCHAIN_MAIN_READS.fetch_add(1, SeqCst) + 1;
            if n > 1 {
                #[allow(unreachable_code)]
                {
                    let e: AppError = kernel::bug!(
                        "STO-017",
                        "run=none conversation=none: real OS keychain read >1 (count={n})"
                    );
                    return Err(e.to_string());
                }
            }
        }
        match entry.get_password() {
            Ok(pw) => Ok(Some(pw)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl KeyringProvider for OsKeyringProvider {
    fn get_password(&self, s: &str, a: &str) -> Result<Option<String>, String> {
        self.read_pw(s, a, true)
    }
    fn get_password_before_write(&self, s: &str, a: &str) -> Result<Option<String>, String> {
        self.read_pw(s, a, false)
    }
    fn set_password(&self, s: &str, a: &str, secret: &str) -> Result<(), String> {
        self.entry(s, a)?
            .set_password(secret)
            .map_err(|e| e.to_string())
    }
    fn delete_password(&self, s: &str, a: &str) -> Result<(), String> {
        match self.entry(s, a)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub struct KeyringSecretStore {
    addr: (String, String),
    fallback_path: PathBuf,
    mutation: Mutex<()>,
    state: Mutex<StoreState>,
    provider: SecretProvider,
}

impl KeyringSecretStore {
    fn new_with(fallback_path: PathBuf, provider: SecretProvider) -> Self {
        let mut st = StoreState::default();
        st.degraded = matches!(provider, SecretProvider::File | SecretProvider::RawFile);
        if matches!(provider, SecretProvider::Memory) {
            st.cache = SecretCache::Doc(Doc::empty());
        }
        Self {
            addr: (KEYRING_SERVICE.into(), DEFAULT_KEYRING_ACCOUNT.into()),
            fallback_path,
            mutation: Mutex::new(()),
            state: Mutex::new(st),
            provider,
        }
    }
    pub fn in_memory() -> Self {
        Self::new_with(PathBuf::new(), SecretProvider::Memory)
    }
    pub fn for_db_path(db_path: &Path) -> AppResult<Self> {
        Self::for_db_path_with_mode(db_path, SecretBackendMode::from_non_entrypoint_env()?)
    }
    pub fn for_db_path_with_mode(db_path: &Path, mode: SecretBackendMode) -> AppResult<Self> {
        let dir = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let p = match mode {
            SecretBackendMode::File => SecretProvider::File,
            m => SecretProvider::Keyring(Arc::new(OsKeyringProvider {
                test_mode: m == SecretBackendMode::TestBlockedOsKeychain,
            })),
        };
        Ok(Self::new_with(dir.join(FALLBACK_SECRET_FILE_NAME), p))
    }
    pub fn for_file_backend(fallback_path: PathBuf) -> Self {
        tracing::debug!(code = "STO-010", fallback = %fallback_path.display(), "Configured local 0600 secret file backend");
        Self::new_with(fallback_path, SecretProvider::RawFile)
    }
    // integration-test-hook: crates/store/tests/secret_configuration.rs and crates/app/tests/diagnose_keychain_truth.rs
    pub fn with_provider(s: &str, a: &str, fb: PathBuf, p: Arc<Kp>) -> Self {
        let mut store = Self::new_with(fb, SecretProvider::Keyring(p));
        store.addr = (s.into(), a.into());
        store
    }
    pub fn fallback_path(&self) -> &Path {
        &self.fallback_path
    }
    // integration-test-hook: crates/store/tests/ce04_secret_slot_merge.rs
    pub fn slot_record(&self, origin: &str) -> AppResult<Option<SlotRecord<GatewaySlot>>> {
        Ok(self.read_doc()?.slot_record(origin))
    }
    fn st(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn tmp_path(&self) -> PathBuf {
        let mut t = self.fallback_path.clone().into_os_string();
        t.push(".tmp");
        t.into()
    }
    fn read_fallback_file(&self) -> AppResult<Option<String>> {
        match fs::read_to_string(&self.fallback_path) {
            Ok(raw) => Ok(Some(raw.trim().to_string()).filter(|s| !s.is_empty())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err("STO-012", "read", &self.fallback_path, e)),
        }
    }
    fn write_fallback(&self, val: Option<&str>) -> AppResult<()> {
        let tmp = self.tmp_path();
        rm_if_exists(&tmp)?;
        let Some(key) = val else {
            return rm_if_exists(&self.fallback_path);
        };
        let io = (|| -> std::io::Result<()> {
            if let Some(p) = self
                .fallback_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                fs::create_dir_all(p)?;
            }
            let mut opts = OpenOptions::new();
            opts.create_new(true).write(true);
            #[cfg(unix)]
            opts.mode(0o600);
            let mut f = opts.open(&tmp)?;
            #[cfg(unix)]
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
            f.write_all(key.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, &self.fallback_path)
        })();
        io.map_err(|e| {
            if let Err(rm) = rm_if_exists(&tmp) {
                tracing::warn!(code = "STO-014", error = %rm, "Failed to clean temporary secret copy");
            }
            io_err("STO-013", "write", &self.fallback_path, e)
        })
    }
    fn read_opt_doc(&self, st: &mut St, rewrite: bool) -> AppResult<Option<Doc>> {
        let Some(raw) = self.read_fallback_file()? else {
            return Ok(None);
        };
        let (doc, legacy) = st.parse_doc(&raw, GATEWAY_ORIGIN, "fallback file")?;
        if rewrite && legacy && !doc.is_empty() {
            if let Err(e) = self.write_fallback(Some(&doc.encode())) {
                tracing::warn!(code = %e.code(), error = %e, "Could not rewrite legacy fallback secret file");
            }
        }
        Ok(Some(doc))
    }
    fn commit(&self, st: &mut St, p: &Kp, doc: &Doc, op: &str, fb: bool) -> AppResult<()> {
        let (svc, acct) = (&self.addr.0, &self.addr.1);
        let synced = if doc.is_empty() {
            p.delete_password(svc, acct)
        } else {
            p.set_password(svc, acct, &doc.encode())
        };
        let Err(err) = synced else {
            st.degraded = false;
            st.ok(op, "os_keychain");
            if let Err(e) = self.write_fallback(None) {
                if fb
                    && matches!(self.read_fallback_file(), Ok(Some(r)) if Doc::parse(&r, GATEWAY_ORIGIN).is_ok())
                {
                    st.cache = SecretCache::Doc(doc.clone());
                    st.degraded = true;
                    st.fail(op, &e);
                    return Err(e);
                }
                tracing::warn!(code = "STO-014", error = %e, "Failed to retire fallback file after keychain write");
                if !fb {
                    st.fail("write", &e);
                }
            }
            return Ok(());
        };
        let msg = format!("OS keychain {op} failed ({err})");
        st.degrade(&self.fallback_path, op, msg);
        if fb {
            self.write_fallback(Some(&doc.only_slot(GATEWAY_ORIGIN).encode()))?;
        }
        Ok(())
    }
    fn load_provider(&self, st: &mut St, p: &Kp) -> AppResult<Doc> {
        st.reads += 1;
        if st.reads > 1 {
            #[allow(unreachable_code)]
            return Err(kernel::bug!(
                "STO-017",
                "run=none conversation=none: keychain store read >1 (count={})",
                st.reads
            ));
        }
        if let Err(e) = rm_if_exists(&self.tmp_path()) {
            tracing::warn!(code = %e.code(), error = %e, "{e}");
        }
        let Ok(stored) = p.get_password(&self.addr.0, &self.addr.1) else {
            let msg = "OS keychain read failed; fell back to 0600 file".into();
            st.degrade(&self.fallback_path, "read", msg);
            return Ok(self.read_opt_doc(st, true)?.unwrap_or_else(Doc::empty));
        };
        st.observed = true;
        let (mut doc, legacy) = match stored.as_deref() {
            Some(r) => st.parse_doc(r, OFFICIAL_GATEWAY_ORIGIN, "keychain")?,
            None => (Doc::empty(), false),
        };
        let (had_fb, ignored) = match self.read_opt_doc(st, false) {
            Ok(Some(fb)) => {
                doc.merge_slot_from(&fb, GATEWAY_ORIGIN, true);
                (true, None)
            }
            Ok(None) => (false, None),
            Err(e) => (false, Some(e)),
        };
        if !legacy && !had_fb {
            st.degraded = false;
            match &ignored {
                Some(e) => st.fail("read", e),
                None => st.ok("read", "os_keychain"),
            }
            return Ok(doc);
        }
        self.commit(st, p, &doc, "write", false)?;
        if let Some(e) = ignored.as_ref().filter(|_| !st.degraded) {
            st.fail("read", e);
        }
        Ok(doc)
    }
    fn loaded_doc(&self, st: &mut St, p: &Kp) -> AppResult<Doc> {
        match &st.cache {
            SecretCache::Doc(d) => Ok(d.clone()),
            SecretCache::Unreadable(code, detail) => Err(user_err(code, detail.clone())),
            _ => self
                .load_provider(st, p)
                .inspect(|d| st.cache = SecretCache::Doc(d.clone()))
                .inspect_err(|e| {
                    st.cache = SecretCache::Unreadable(e.code().into(), e.detail().into())
                }),
        }
    }
    fn read_doc(&self) -> AppResult<Doc> {
        let mut st = self.st();
        match &self.provider {
            SecretProvider::RawFile => Err(raw_entry_bug()),
            SecretProvider::Memory => {
                let d = match &st.cache {
                    SecretCache::Doc(d) => d.clone(),
                    _ => Doc::empty(),
                };
                st.ok("read", "memory");
                Ok(d)
            }
            SecretProvider::File => {
                let res = self
                    .read_opt_doc(&mut st, true)
                    .map(|d| d.unwrap_or_else(Doc::empty))
                    .inspect(|d| st.cache = SecretCache::Doc(d.clone()));
                st.finish("read", "file_0600", res)
            }
            SecretProvider::Keyring(p) => self.loaded_doc(&mut st, p.as_ref()),
        }
    }
    fn with_own<T>(&self, f: impl FnOnce(&StoredSlot) -> Option<T>) -> AppResult<Option<T>> {
        Ok(self.read_doc()?.gateways.get(GATEWAY_ORIGIN).and_then(f))
    }
    fn update_kc(&self, st: &mut St, p: &Kp, ch: SlotChange<'_>, op: &str) -> AppResult<()> {
        let mut doc = self.loaded_doc(st, p)?;
        let Ok(stored) = p.get_password_before_write(&self.addr.0, &self.addr.1) else {
            if !self.fallback_path.is_dir() {
                let fb = self
                    .read_opt_doc(st, false)
                    .inspect_err(|e| st.fail(op, e))?;
                if let Some(fb) = fb {
                    doc.merge_slot_from(&fb, GATEWAY_ORIGIN, true);
                }
            }
            ch.apply(&mut doc, GATEWAY_ORIGIN, !st.observed);
            let msg = format!("OS keychain read before {op} failed; saved to 0600 file");
            st.degrade(&self.fallback_path, op, msg);
            let own = doc.only_slot(GATEWAY_ORIGIN);
            self.write_fallback(Some(&own.encode()))
                .inspect_err(|e| st.fail(op, e))?;
            st.cache = SecretCache::Doc(own);
            return Ok(());
        };
        st.observed = true;
        let cached = doc;
        doc = match stored.as_deref() {
            Some(r) => st.parse_doc(r, OFFICIAL_GATEWAY_ORIGIN, "keychain")?.0,
            None => Doc::empty(),
        };
        doc.merge_slot_from(&cached, GATEWAY_ORIGIN, false);
        if let Ok(Some(fb)) = self.read_opt_doc(st, false) {
            doc.merge_slot_from(&fb, GATEWAY_ORIGIN, true);
        }
        ch.apply(&mut doc, GATEWAY_ORIGIN, false);
        self.commit(st, p, &doc, op, true)?;
        st.cache = SecretCache::Doc(doc);
        Ok(())
    }
    fn update_slot(&self, ch: SlotChange<'_>) -> AppResult<()> {
        let _guard = self.mutation.lock().unwrap_or_else(|p| p.into_inner());
        let is_del = matches!(ch, SlotChange::Key(None) | SlotChange::ClearAccount(_));
        let op = if is_del { "delete" } else { "write" };
        let mut st = self.st();
        match &self.provider {
            SecretProvider::RawFile => {
                let SlotChange::Key(key) = ch else {
                    return Err(raw_entry_bug());
                };
                let res = self
                    .write_fallback(key)
                    .inspect(|()| st.cache = SecretCache::Raw(key.map(Secret::new)));
                st.finish(op, "file_0600", res)
            }
            SecretProvider::Memory => {
                if let SecretCache::Doc(doc) = &mut st.cache {
                    ch.apply(doc, GATEWAY_ORIGIN, false);
                }
                st.ok(op, "memory");
                Ok(())
            }
            SecretProvider::File => {
                let read = if self.fallback_path.is_dir() {
                    Ok(None)
                } else {
                    self.read_opt_doc(&mut st, true)
                };
                let res = read.and_then(|opt| {
                    let mut doc = opt.unwrap_or_else(Doc::empty);
                    ch.apply(&mut doc, GATEWAY_ORIGIN, false);
                    let enc = (!doc.is_empty()).then(|| doc.encode());
                    self.write_fallback(enc.as_deref())
                        .map(|()| st.cache = SecretCache::Doc(doc))
                });
                st.finish(op, "file_0600", res)
            }
            SecretProvider::Keyring(p) => self.update_kc(&mut st, p.as_ref(), ch, op),
        }
    }
    pub fn get_api_key(&self) -> AppResult<Option<String>> {
        if matches!(self.provider, SecretProvider::RawFile) {
            let mut st = self.st();
            let res = self
                .read_fallback_file()
                .inspect(|v| st.cache = SecretCache::Raw(v.as_deref().map(Secret::new)));
            return st.finish("read", "file_0600", res);
        }
        Ok(self.read_doc()?.api_key(GATEWAY_ORIGIN))
    }
    pub fn get_cached_api_key(&self) -> Option<String> {
        match &self.st().cache {
            SecretCache::Raw(c) => c.as_ref().map(|s| s.expose().to_string()),
            SecretCache::Doc(d) => d.api_key(GATEWAY_ORIGIN),
            SecretCache::Unloaded | SecretCache::Unreadable(..) => None,
        }
    }
    pub fn set_api_key(&self, key: &str) -> AppResult<()> {
        let t = key.trim();
        self.update_slot(SlotChange::Key((!t.is_empty()).then_some(t)))
    }
    pub fn delete_api_key(&self) -> AppResult<()> {
        self.update_slot(SlotChange::Key(None))
    }
    pub fn get_sign_in(&self) -> AppResult<Option<GatewaySignIn>> {
        self.with_own(StoredSlot::sign_in)
    }
    pub fn set_sign_in(&self, sign_in: &GatewaySignIn) -> AppResult<()> {
        self.update_slot(SlotChange::SignIn(sign_in))
    }
    pub fn ensure_device_id(&self) -> AppResult<String> {
        if let Some(id) = self.with_own(|s| s.device_id.clone())? {
            return Ok(id);
        }
        let mut b = [0_u8; 16];
        getrandom::fill(&mut b).map_err(|e| AppError::Internal(e.to_string()))?;
        let id = URL_SAFE_NO_PAD.encode(b);
        self.update_slot(SlotChange::DeviceId(&id))?;
        Ok(self.with_own(|s| s.device_id.clone())?.unwrap_or(id))
    }
    pub fn set_app_key(&self, key: &Secret) -> AppResult<()> {
        if key.is_empty() {
            return Err(AppError::Storage("The App Key is empty".into()));
        }
        self.update_slot(SlotChange::AppKey(key.expose()))
    }
    pub fn key_source(&self) -> AppResult<Option<String>> {
        self.with_own(|s| s.key_source.clone())
    }
    pub fn clear_account(&self, clear_app_key: bool) -> AppResult<()> {
        self.update_slot(SlotChange::ClearAccount(clear_app_key))
    }
    pub fn is_degraded(&self) -> bool {
        self.st().degraded
    }
    pub fn last_op(&self) -> SecretLastOp {
        self.st().last_op.clone()
    }
}

#[cfg(test)]
#[path = "secret_document_tests.rs"]
mod doc_tests;

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "secrets_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "secrets_formal_tests.rs"]
mod formal_kani;
