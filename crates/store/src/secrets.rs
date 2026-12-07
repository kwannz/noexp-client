//! 职责：管理应用目录的受限密钥文件、分槽版本文档与测试内存后端。
//! 边界与依赖：文件操作集中于本模块；依赖 kernel、serde、chrono 及标准文件锁，宫殿复用原始文件模式。
//! 核心不变量：写锁内重读磁盘，按槽推进代际与逻辑时间；0600 临时文件同步并原子替换，失败不保留可用缓存。

#![allow(unexpected_cfgs)]

use std::cmp::Ordering;
use std::collections::BTreeMap;
#[cfg(not(windows))]
use std::fs::OpenOptions;
use std::fs::{self, File};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use kernel::{AppError, AppResult, ErrorClass, Secret, GATEWAY_ORIGIN};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const SECRET_FILE_NAME: &str = ".noexp_secret";
pub(crate) const NEWER_DOCUMENT_CODE: &str = "STO-025";
pub(crate) const UNREADABLE_DOCUMENT_CODE: &str = "STO-026";
const VERSION: u64 = 1;
const KEY_SOURCE_MANUAL: &str = "manual";
const KEY_SOURCE_APP: &str = "app";

#[cfg(windows)]
#[path = "secrets_windows.rs"]
mod windows_file;

type Doc = GatewayDocument;

fn is_zero<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn next_monotonic_ts(prev_ts: i64) -> AppResult<i64> {
    let logical = prev_ts.checked_add(1).ok_or_else(metadata_exhausted)?;
    Ok(Utc::now().timestamp_millis().max(1).max(logical))
}
fn metadata_exhausted() -> AppError {
    user_err(
        "STO-028",
        "The saved secret version cannot advance; restore a valid secret file",
    )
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

/// Canonicalizes an HTTP origin for slot lookup. Provider base URLs may carry a path; the
/// origin is the scheme, host and non-default port. Only public HTTPS origins are accepted.
pub fn normalize_origin(raw: &str) -> AppResult<String> {
    let normalized = kernel::normalize_provider_base_url(raw)?;
    let (scheme, rest) = normalized
        .split_once("://")
        .ok_or_else(|| user_err("STO-029", "Origin must contain a scheme and host"))?;
    let authority_end = rest.find('/').unwrap_or(rest.len());
    Ok(format!("{scheme}://{}", &rest[..authority_end]))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretBackendMode {
    File,
    Memory,
}

impl SecretBackendMode {
    pub fn from_entrypoint_env() -> AppResult<Self> {
        let test_mode = kernel::env::TEST_MODE.get()? || cfg!(test);
        match kernel::env::SECRET_BACKEND.get()? {
            None | Some("file") => Ok(Self::File),
            Some("memory") if test_mode => Ok(Self::Memory),
            Some("memory") => Err(user_err(
                "STO-016",
                "Memory secret storage is available only in test mode",
            )),
            Some(_) => Err(user_err(
                "STO-016",
                "Use file secret storage; OS keychain storage is no longer supported",
            )),
        }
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
    fn bump(&mut self, blind: bool) -> AppResult<()> {
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(metadata_exhausted)?;
        let timestamp = next_monotonic_ts(self.updated_at_ms)?;
        self.generation = generation;
        self.updated_at_ms = timestamp;
        self.blind_degraded = blind;
        Ok(())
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
    pub(crate) fn merge_slot_from(
        &mut self,
        other: &Doc,
        own: &str,
        from_fb: bool,
    ) -> AppResult<()> {
        let Some(mut rhs) = other.gateways.get(own).cloned() else {
            let unver = self
                .gateways
                .get(own)
                .is_some_and(|l| (l.generation, l.updated_at_ms) == (0, 0));
            if from_fb && unver {
                self.gateways.remove(own);
            }
            return Ok(());
        };
        let Some(mut lhs) = self.gateways.get(own).cloned() else {
            rhs.blind_degraded = false;
            self.gateways.insert(own.into(), rhs);
            return Ok(());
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
            win.generation = lose
                .generation
                .checked_add(1)
                .ok_or_else(metadata_exhausted)?;
            win.updated_at_ms = next_monotonic_ts(win.updated_at_ms.max(lose.updated_at_ms))?;
        }
        self.gateways.insert(own.into(), win);
        Ok(())
    }
    pub fn only_slot(&self, origin: &str) -> Doc {
        let mut d = Self::empty();
        if let Some(s) = self.gateways.get(origin) {
            d.gateways.insert(origin.into(), s.clone());
        }
        d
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
    fn apply(self, doc: &mut Doc, origin: &str, blind: bool) -> AppResult<()> {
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
                s.bump(blind)?;
            }
            Self::Key(_) if can_clear => {
                let s = doc.slot_mut(origin);
                (s.api_key, s.key_source) = (None, None);
                s.bump(blind)?;
            }
            Self::SignIn(si) => {
                let s = doc.slot_mut(origin);
                s.oauth = Some(StoredOAuth {
                    client_id: si.client_id.clone(),
                    refresh_token: si.refresh_token.expose().into(),
                    extra: Map::new(),
                });
                s.bump(blind)?;
            }
            Self::DeviceId(id) => {
                let s = doc.slot_mut(origin);
                if s.device_id.is_none() {
                    s.device_id = Some(id.into());
                    s.bump(blind)?;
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
                s.bump(blind)?;
            }
            _ => {}
        }
        Ok(())
    }
}

enum SecretProvider {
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
}

#[derive(Default)]
struct StoreState {
    cache: SecretCache,
    last_op: SecretLastOp,
}

impl StoreState {
    fn finish<T>(&mut self, op: &str, backend: &str, result: AppResult<T>) -> AppResult<T> {
        match &result {
            Ok(_) => {
                self.last_op = SecretLastOp::Succeeded {
                    op: op.into(),
                    backend: backend.into(),
                }
            }
            Err(error) => {
                self.cache = SecretCache::Unloaded;
                self.last_op = SecretLastOp::Failed {
                    op: op.into(),
                    error_code: error.code().into(),
                    detail: error.to_string(),
                };
            }
        }
        result
    }
}

pub struct SecretStore {
    secret_path: PathBuf,
    state: Mutex<StoreState>,
    provider: SecretProvider,
}

impl SecretStore {
    fn new_with(secret_path: PathBuf, provider: SecretProvider) -> Self {
        let cache = match provider {
            SecretProvider::Memory => SecretCache::Doc(Doc::empty()),
            _ => SecretCache::Unloaded,
        };
        Self {
            secret_path,
            state: Mutex::new(StoreState {
                cache,
                ..StoreState::default()
            }),
            provider,
        }
    }
    pub fn in_memory() -> Self {
        Self::new_with(PathBuf::new(), SecretProvider::Memory)
    }
    pub fn for_db_path(db_path: &Path) -> AppResult<Self> {
        Self::for_db_path_with_mode(db_path, SecretBackendMode::from_entrypoint_env()?)
    }
    pub fn for_db_path_with_mode(db_path: &Path, mode: SecretBackendMode) -> AppResult<Self> {
        let dir = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Ok(match mode {
            SecretBackendMode::File => {
                Self::new_with(dir.join(SECRET_FILE_NAME), SecretProvider::File)
            }
            SecretBackendMode::Memory => Self::in_memory(),
        })
    }
    pub fn for_file_backend(secret_path: PathBuf) -> Self {
        Self::new_with(secret_path, SecretProvider::RawFile)
    }
    pub fn secret_path(&self) -> &Path {
        &self.secret_path
    }
    // integration-test-hook: crates/store/tests/ledger_secrets_props.rs
    pub fn slot_record(&self, origin: &str) -> AppResult<Option<SlotRecord<GatewaySlot>>> {
        Ok(self.read_doc()?.slot_record(origin))
    }
    fn st(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn sibling_path(&self, suffix: &str) -> PathBuf {
        let mut path = self.secret_path.clone().into_os_string();
        path.push(suffix);
        path.into()
    }
    fn parent_dir(&self) -> &Path {
        self.secret_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }
    #[cfg(not(windows))]
    fn private_options() -> OpenOptions {
        let options = OpenOptions::new();
        #[cfg(unix)]
        let options = {
            let mut options = options;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            options
        };
        options
    }
    fn private_open(
        path: &Path,
        write: bool,
        create: bool,
        exclusive: bool,
    ) -> std::io::Result<File> {
        #[cfg(windows)]
        return windows_file::open(path, write, create, exclusive);
        #[cfg(not(windows))]
        Self::private_options()
            .read(true)
            .write(write)
            .create(create)
            .create_new(exclusive)
            .open(path)
    }
    fn restrict_file(file: &File) -> std::io::Result<()> {
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(std::io::Error::other(
                "The secret path must be a regular file",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.nlink() != 1 {
                return Err(std::io::Error::other(
                    "The secret file must not have hard links",
                ));
            }
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(windows)]
        windows_file::restrict(file)?;
        Ok(())
    }
    fn lock_file(&self) -> AppResult<File> {
        let lock_path = self.sibling_path(".lock");
        let result = (|| -> std::io::Result<File> {
            fs::create_dir_all(self.parent_dir())?;
            let lock = Self::private_open(&lock_path, true, true, false)?;
            Self::restrict_file(&lock)?;
            lock.lock()?;
            Ok(lock)
        })();
        result.map_err(|error| io_err("STO-013", "lock", &lock_path, error))
    }
    fn sync_directory(&self) -> AppResult<()> {
        #[cfg(unix)]
        File::open(self.parent_dir())
            .and_then(|dir| dir.sync_all())
            .map_err(|error| io_err("STO-013", "sync directory for", &self.secret_path, error))?;
        Ok(())
    }
    fn read_file(&self) -> AppResult<Option<String>> {
        let mut file = match Self::private_open(&self.secret_path, false, false, false) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_err("STO-012", "read", &self.secret_path, error)),
        };
        let result = (|| -> std::io::Result<String> {
            Self::restrict_file(&file)?;
            let mut raw = String::new();
            file.read_to_string(&mut raw)?;
            Ok(raw)
        })();
        result
            .map(|raw| Some(raw.trim().to_owned()))
            .map_err(|error| io_err("STO-012", "read", &self.secret_path, error))
    }
    // The caller holds the stable sibling lock across reading, merging, replacement and directory sync.
    fn write_file(&self, value: Option<&str>) -> AppResult<()> {
        let temporary = self.sibling_path(".tmp");
        rm_if_exists(&temporary)?;
        let Some(value) = value else {
            rm_if_exists(&self.secret_path)?;
            return self.sync_directory();
        };
        let result = (|| -> std::io::Result<()> {
            let mut file = Self::private_open(&temporary, true, false, true)?;
            Self::restrict_file(&file)?;
            file.write_all(value.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temporary, &self.secret_path)
        })();
        if let Err(error) = result {
            if let Err(cleanup) = rm_if_exists(&temporary) {
                tracing::warn!(code = "STO-014", error = %cleanup, "Failed to remove temporary secret file");
            }
            return Err(io_err("STO-013", "write", &self.secret_path, error));
        }
        self.sync_directory()
    }
    fn read_file_doc(&self) -> AppResult<Doc> {
        rm_if_exists(&self.sibling_path(".tmp"))?;
        let Some(raw) = self.read_file()? else {
            let doc = Doc::empty();
            self.write_file(Some(&doc.encode()))?;
            return Ok(doc);
        };
        let (doc, legacy) = Doc::parse(&raw, GATEWAY_ORIGIN)?;
        if legacy {
            self.write_file(Some(&doc.encode()))?;
        }
        Ok(doc)
    }
    fn read_doc(&self) -> AppResult<Doc> {
        let mut state = self.st();
        let backend = if matches!(self.provider, SecretProvider::Memory) {
            "memory"
        } else {
            "file_0600"
        };
        let result = (|| {
            let doc = match self.provider {
                SecretProvider::RawFile => return Err(raw_entry_bug()),
                SecretProvider::Memory => match &state.cache {
                    SecretCache::Doc(doc) => doc.clone(),
                    _ => Doc::empty(),
                },
                SecretProvider::File => {
                    let _lock = self.lock_file()?;
                    self.read_file_doc()?
                }
            };
            state.cache = SecretCache::Doc(doc.clone());
            Ok(doc)
        })();
        state.finish("read", backend, result)
    }
    fn with_own<T>(&self, value: impl FnOnce(&StoredSlot) -> Option<T>) -> AppResult<Option<T>> {
        Ok(self
            .read_doc()?
            .gateways
            .get(GATEWAY_ORIGIN)
            .and_then(value))
    }
    fn changed_doc(mut doc: Doc, change: SlotChange<'_>) -> AppResult<Doc> {
        let mut candidate = doc.only_slot(GATEWAY_ORIGIN);
        change.apply(&mut candidate, GATEWAY_ORIGIN, false)?;
        doc.merge_slot_from(&candidate, GATEWAY_ORIGIN, false)?;
        Ok(doc)
    }
    fn changed_doc_for(mut doc: Doc, origin: &str, change: SlotChange<'_>) -> AppResult<Doc> {
        let mut candidate = doc.only_slot(origin);
        change.apply(&mut candidate, origin, false)?;
        doc.merge_slot_from(&candidate, origin, false)?;
        Ok(doc)
    }
    fn origin_unsupported() -> AppError {
        user_err(
            "STO-029",
            "Origin-scoped API keys require the shared secret document, not a raw palace secret file",
        )
    }
    fn update_slot(&self, change: SlotChange<'_>) -> AppResult<()> {
        let op = if matches!(change, SlotChange::Key(None) | SlotChange::ClearAccount(_)) {
            "delete"
        } else {
            "write"
        };
        let backend = if matches!(self.provider, SecretProvider::Memory) {
            "memory"
        } else {
            "file_0600"
        };
        let mut state = self.st();
        let result = (|| {
            match self.provider {
                SecretProvider::RawFile => {
                    let SlotChange::Key(key) = change else {
                        return Err(raw_entry_bug());
                    };
                    let _lock = self.lock_file()?;
                    self.write_file(key)?;
                    state.cache = SecretCache::Raw(key.map(Secret::new));
                }
                SecretProvider::Memory => {
                    let doc = match &state.cache {
                        SecretCache::Doc(doc) => doc.clone(),
                        _ => Doc::empty(),
                    };
                    state.cache = SecretCache::Doc(Self::changed_doc(doc, change)?);
                }
                SecretProvider::File => {
                    let _lock = self.lock_file()?;
                    let doc = Self::changed_doc(self.read_file_doc()?, change)?;
                    self.write_file(Some(&doc.encode()))?;
                    state.cache = SecretCache::Doc(doc);
                }
            }
            Ok(())
        })();
        state.finish(op, backend, result)
    }
    fn update_slot_for_origin(&self, origin: &str, change: SlotChange<'_>) -> AppResult<()> {
        let origin = normalize_origin(origin)?;
        let op = if matches!(change, SlotChange::Key(None) | SlotChange::ClearAccount(_)) {
            "delete"
        } else {
            "write"
        };
        let backend = if matches!(self.provider, SecretProvider::Memory) {
            "memory"
        } else {
            "file_0600"
        };
        let mut state = self.st();
        let result = (|| {
            match self.provider {
                SecretProvider::RawFile => Err(Self::origin_unsupported())?,
                SecretProvider::Memory => {
                    let doc = match &state.cache {
                        SecretCache::Doc(doc) => doc.clone(),
                        _ => Doc::empty(),
                    };
                    state.cache = SecretCache::Doc(Self::changed_doc_for(doc, &origin, change)?);
                }
                SecretProvider::File => {
                    let _lock = self.lock_file()?;
                    let doc = Self::changed_doc_for(self.read_file_doc()?, &origin, change)?;
                    self.write_file(Some(&doc.encode()))?;
                    state.cache = SecretCache::Doc(doc);
                }
            }
            Ok(())
        })();
        state.finish(op, backend, result)
    }
    fn get_origin_key(&self, origin: &str) -> AppResult<Option<String>> {
        if matches!(self.provider, SecretProvider::RawFile) {
            return Err(Self::origin_unsupported());
        }
        let origin = normalize_origin(origin)?;
        Ok(self.read_doc()?.api_key(&origin))
    }
    fn set_origin_key(&self, origin: &str, key: &str) -> AppResult<()> {
        let key = key.trim();
        self.update_slot_for_origin(origin, SlotChange::Key((!key.is_empty()).then_some(key)))
    }
    fn delete_origin_key(&self, origin: &str) -> AppResult<()> {
        self.update_slot_for_origin(origin, SlotChange::Key(None))
    }
    pub fn get_api_key(&self) -> AppResult<Option<String>> {
        if matches!(self.provider, SecretProvider::RawFile) {
            let mut state = self.st();
            let result = (|| {
                let _lock = self.lock_file()?;
                rm_if_exists(&self.sibling_path(".tmp"))?;
                let key = self.read_file()?.filter(|key| !key.is_empty());
                state.cache = SecretCache::Raw(key.as_deref().map(Secret::new));
                Ok(key)
            })();
            return state.finish("read", "file_0600", result);
        }
        Ok(self.read_doc()?.api_key(GATEWAY_ORIGIN))
    }
    pub fn get_cached_api_key(&self) -> Option<String> {
        match &self.st().cache {
            SecretCache::Raw(key) => key.as_ref().map(|key| key.expose().to_owned()),
            SecretCache::Doc(doc) => doc.api_key(GATEWAY_ORIGIN),
            SecretCache::Unloaded => None,
        }
    }
    pub fn set_api_key(&self, key: &str) -> AppResult<()> {
        let key = key.trim();
        self.update_slot(SlotChange::Key((!key.is_empty()).then_some(key)))
    }
    pub fn delete_api_key(&self) -> AppResult<()> {
        self.update_slot(SlotChange::Key(None))
    }
    /// Reads the key stored for one canonical origin (the NOEXP gateway or an external provider).
    pub fn get_api_key_for_origin(&self, origin: &str) -> AppResult<Option<String>> {
        self.get_origin_key(origin)
    }
    /// Writes the key for one canonical origin. Other origins' slots are re-read under the
    /// file lock and merged, never overwritten from this instance's cache.
    pub fn set_api_key_for_origin(&self, origin: &str, key: &str) -> AppResult<()> {
        self.set_origin_key(origin, key)
    }
    /// Deletes the key for one canonical origin, leaving every other origin untouched.
    pub fn delete_api_key_for_origin(&self, origin: &str) -> AppResult<()> {
        self.delete_origin_key(origin)
    }
    pub fn get_sign_in(&self) -> AppResult<Option<GatewaySignIn>> {
        self.with_own(StoredSlot::sign_in)
    }
    pub fn set_sign_in(&self, sign_in: &GatewaySignIn) -> AppResult<()> {
        self.update_slot(SlotChange::SignIn(sign_in))
    }
    pub fn ensure_device_id(&self) -> AppResult<String> {
        if let Some(id) = self.with_own(|slot| slot.device_id.clone())? {
            return Ok(id);
        }
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| AppError::Internal(error.to_string()))?;
        self.update_slot(SlotChange::DeviceId(&URL_SAFE_NO_PAD.encode(bytes)))?;
        self.with_own(|slot| slot.device_id.clone())?
            .ok_or_else(|| bad_doc("Missing saved device identity"))
    }
    pub fn set_app_key(&self, key: &Secret) -> AppResult<()> {
        if key.is_empty() {
            return Err(AppError::Storage("The App Key is empty".into()));
        }
        self.update_slot(SlotChange::AppKey(key.expose()))
    }
    pub fn key_source(&self) -> AppResult<Option<String>> {
        self.with_own(|slot| slot.key_source.clone())
    }
    pub fn clear_account(&self, clear_app_key: bool) -> AppResult<()> {
        self.update_slot(SlotChange::ClearAccount(clear_app_key))
    }
    pub fn last_op(&self) -> SecretLastOp {
        self.st().last_op.clone()
    }
}

impl kernel::SecretStore for SecretStore {
    fn get_api_key_for_origin(&self, origin: &str) -> AppResult<Option<String>> {
        self.get_origin_key(origin)
    }
    fn set_api_key_for_origin(&self, origin: &str, api_key: &str) -> AppResult<()> {
        self.set_origin_key(origin, api_key)
    }
    fn delete_api_key_for_origin(&self, origin: &str) -> AppResult<()> {
        self.delete_origin_key(origin)
    }
}

#[cfg(test)]
#[path = "secret_document_tests.rs"]
mod doc_tests;
#[cfg(kani)]
#[path = "secrets_formal_tests.rs"]
mod formal_kani;
#[cfg(test)]
#[path = "secrets_formal_tests.rs"]
mod formal_tests;
#[cfg(test)]
#[path = "secrets_origin_tests.rs"]
mod origin_tests;
#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
