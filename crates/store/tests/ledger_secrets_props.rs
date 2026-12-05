//! 职责：留存台账第 7 类（系统钥匙串、正式/灰度分槽、`0600` 降级文件与 OAuth 代际合并）全称属性测试。
//! 边界与依赖：作为 `crates/store` 集成测试运行，仅驱动 `KeyringSecretStore`、`KeyringProvider` 与独立 `tempfile` 目录，绝不触碰真实系统钥匙串。
//! 核心不变量/约束：单实例主钥匙串读取最多 1 次；正式/灰度槽位严格隔离；降级文件原子 `0600` 且拒绝符号链接穿透；按槽单调 `generation` 合并永不复活已消费或已吊销的 refresh token（`CE-04`）。

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{Secret, GATEWAY_ORIGIN};
use proptest::prelude::*;
use serde_json::{json, Value};
use store::{GatewaySignIn, KeyringProvider, KeyringSecretStore};
use tempfile::tempdir;

fn peer_gateway_origin() -> &'static str {
    if GATEWAY_ORIGIN == "https://ai.noexp.net" {
        "https://pro.noexp.net"
    } else {
        "https://ai.noexp.net"
    }
}

struct FaultInjectingKeyring {
    entry: Mutex<Option<String>>,
    locked: AtomicBool,
    load_reads: AtomicUsize,
    pre_write_reads: AtomicUsize,
}

impl FaultInjectingKeyring {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            entry: Mutex::new(None),
            locked: AtomicBool::new(false),
            load_reads: AtomicUsize::new(0),
            pre_write_reads: AtomicUsize::new(0),
        })
    }

    fn set_locked(&self, locked: bool) {
        self.locked.store(locked, Ordering::SeqCst);
    }

    fn is_locked(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    fn reset_instance_load_reads(&self) {
        self.load_reads.store(0, Ordering::SeqCst);
    }

    fn instance_load_reads(&self) -> usize {
        self.load_reads.load(Ordering::SeqCst)
    }

    fn raw_entry(&self) -> Option<String> {
        self.entry.lock().unwrap().clone()
    }

    /// Simulates the other build (`official` vs `gray`) concurrently updating its own slot
    /// directly inside the shared keychain entry while unlocked.
    fn mutate_peer_slot(
        &self,
        peer_origin: &str,
        api_key: Option<&str>,
        rt: Option<&str>,
        gen: u64,
    ) {
        let mut guard = self.entry.lock().unwrap();
        let mut root: Value = guard
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!({ "v": 1, "gateways": {} }));
        let mut slot = json!({
            "generation": gen,
            "updated_at_ms": (1_700_000_000_000_i64 + gen as i64),
        });
        if let Some(k) = api_key {
            slot["api_key"] = Value::String(k.to_string());
            slot["key_source"] = Value::String("manual".to_string());
        }
        if let Some(r) = rt {
            slot["oauth"] = json!({
                "client_id": "peer-client",
                "refresh_token": r,
            });
        }
        root["gateways"][peer_origin] = slot;
        *guard = Some(root.to_string());
    }

    fn read_peer_slot(&self, peer_origin: &str) -> Option<(Option<String>, Option<String>, u64)> {
        let raw = self.entry.lock().unwrap().clone()?;
        let root: Value = serde_json::from_str(&raw).ok()?;
        let s = root.get("gateways")?.get(peer_origin)?;
        let key = s.get("api_key").and_then(Value::as_str).map(str::to_owned);
        let rt = s
            .pointer("/oauth/refresh_token")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let gen = s.get("generation").and_then(Value::as_u64).unwrap_or(0);
        Some((key, rt, gen))
    }
}

impl KeyringProvider for FaultInjectingKeyring {
    fn get_password(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        self.load_reads.fetch_add(1, Ordering::SeqCst);
        if self.is_locked() {
            return Err("simulated OS keychain locked on load".into());
        }
        Ok(self.entry.lock().unwrap().clone())
    }

    fn get_password_before_write(&self, _s: &str, _a: &str) -> Result<Option<String>, String> {
        self.pre_write_reads.fetch_add(1, Ordering::SeqCst);
        if self.is_locked() {
            return Err("simulated OS keychain locked before write".into());
        }
        Ok(self.entry.lock().unwrap().clone())
    }

    fn set_password(&self, _s: &str, _a: &str, secret: &str) -> Result<(), String> {
        if self.is_locked() {
            return Err("simulated OS keychain locked on write".into());
        }
        *self.entry.lock().unwrap() = Some(secret.to_string());
        Ok(())
    }

    fn delete_password(&self, _s: &str, _a: &str) -> Result<(), String> {
        if self.is_locked() {
            return Err("simulated OS keychain locked on delete".into());
        }
        *self.entry.lock().unwrap() = None;
        Ok(())
    }
}

#[derive(Debug, Clone)]
enum SecretOp {
    SetManualKey(u8),
    SetAppKey(u8),
    DeleteKey,
    SetSignIn(u8),
    OAuthConsumeBeforeRefresh {
        crash_or_token_sent: bool,
        next_tok: u8,
    },
    ClearAccount {
        clear_app_key: bool,
    },
    ReadState,
    SetKeychainLocked(bool),
    PeerBuildMutate {
        key: Option<u8>,
        rt: Option<u8>,
    },
    SimulateRestartWithStaleTmp,
}

fn secret_op_strategy() -> impl Strategy<Value = SecretOp> {
    prop_oneof![
        (1_u8..=40).prop_map(SecretOp::SetManualKey),
        (1_u8..=40).prop_map(SecretOp::SetAppKey),
        Just(SecretOp::DeleteKey),
        (1_u8..=60).prop_map(SecretOp::SetSignIn),
        (any::<bool>(), 61_u8..=120).prop_map(|(crash_or_token_sent, next_tok)| {
            SecretOp::OAuthConsumeBeforeRefresh {
                crash_or_token_sent,
                next_tok,
            }
        }),
        any::<bool>().prop_map(|clear_app_key| SecretOp::ClearAccount { clear_app_key }),
        Just(SecretOp::ReadState),
        any::<bool>().prop_map(SecretOp::SetKeychainLocked),
        (prop::option::of(1_u8..=20), prop::option::of(1_u8..=20))
            .prop_map(|(key, rt)| SecretOp::PeerBuildMutate { key, rt }),
        Just(SecretOp::SimulateRestartWithStaleTmp),
    ]
}

proptest! {
    #[test]
    fn prop_slot_isolation_single_read_atomic_0600_and_monotonic_oauth_merge(
        ops in prop::collection::vec(secret_op_strategy(), 8..=26),
    ) {
        let dir = tempdir().expect("tempdir");
        let fb_path = dir.path().join(".noexp_secret");
        let tmp_path = dir.path().join(".noexp_secret.tmp");
        let keyring = FaultInjectingKeyring::new();
        let peer_origin = peer_gateway_origin();

        let mut store = KeyringSecretStore::with_provider(
            "ai.noexp.workspace",
            "gateway_api_key",
            fb_path.clone(),
            Arc::clone(&keyring) as Arc<dyn KeyringProvider>,
        );

        let mut expected_key: Option<String> = None;
        let mut expected_key_source: Option<&'static str> = None;
        let mut expected_rt: Option<String> = None;
        let mut revoked_rts: Vec<String> = Vec::new();
        let mut expected_peer: Option<(Option<String>, Option<String>, u64)> = None;
        let mut peer_gen: u64 = 0;
        let mut last_seen_own_gen: u64 = 0;
        // Track whether keychain was ever unlocked since the latest own mutation when restarting
        // without fallback: note that degraded writes always go to `.noexp_secret`, so own state
        // survives restarts regardless of lock state!
        let mut readable_when_locked = true;
        let mut instance_blind_cold_start = false;
        let mut instance_unreconciled_blind = false;

        for op in ops {
            let note_mutation = |expected_key: &mut Option<String>,
                                     expected_key_source: &mut Option<&'static str>,
                                     expected_rt: &mut Option<String>,
                                     revoked_rts: &mut Vec<String>,
                                     is_locked: bool,
                                     blind: &mut bool,
                                     unreconciled_blind: &mut bool,
                                     readable: &mut bool| {
                if *blind {
                    if is_locked {
                        // A blind mutation during a locked cold start (without `.noexp_secret`)
                        // creates a newer `blind_degraded` slot snapshot starting from empty.
                        *expected_key = None;
                        *expected_key_source = None;
                        if let Some(old) = expected_rt.take() {
                            revoked_rts.push(old);
                        }
                        *unreconciled_blind = true;
                    }
                    *blind = false;
                }
                if !is_locked {
                    *unreconciled_blind = false;
                }
                *readable = true;
            };

            match op {
                SecretOp::SetManualKey(n) => {
                    note_mutation(
                        &mut expected_key,
                        &mut expected_key_source,
                        &mut expected_rt,
                        &mut revoked_rts,
                        keyring.is_locked(),
                        &mut instance_blind_cold_start,
                        &mut instance_unreconciled_blind,
                        &mut readable_when_locked,
                    );
                    let k = format!("sk-own-manual-{n}");
                    store.set_api_key(&k).expect("set_api_key");
                    expected_key = Some(k);
                    expected_key_source = Some("manual");
                }
                SecretOp::SetAppKey(n) => {
                    note_mutation(
                        &mut expected_key,
                        &mut expected_key_source,
                        &mut expected_rt,
                        &mut revoked_rts,
                        keyring.is_locked(),
                        &mut instance_blind_cold_start,
                        &mut instance_unreconciled_blind,
                        &mut readable_when_locked,
                    );
                    let k = format!("sk-own-app-{n}");
                    store.set_app_key(&Secret::new(&k)).expect("set_app_key");
                    expected_key = Some(k);
                    expected_key_source = Some("app");
                }
                SecretOp::DeleteKey => {
                    note_mutation(
                        &mut expected_key,
                        &mut expected_key_source,
                        &mut expected_rt,
                        &mut revoked_rts,
                        keyring.is_locked(),
                        &mut instance_blind_cold_start,
                        &mut instance_unreconciled_blind,
                        &mut readable_when_locked,
                    );
                    store.delete_api_key().expect("delete_api_key");
                    expected_key = None;
                    expected_key_source = None;
                }
                SecretOp::SetSignIn(n) => {
                    note_mutation(
                        &mut expected_key,
                        &mut expected_key_source,
                        &mut expected_rt,
                        &mut revoked_rts,
                        keyring.is_locked(),
                        &mut instance_blind_cold_start,
                        &mut instance_unreconciled_blind,
                        &mut readable_when_locked,
                    );
                    if let Some(prev) = expected_rt.take() {
                        revoked_rts.push(prev);
                    }
                    let rt = format!("rt_own_{n}_{}", revoked_rts.len());
                    store
                        .set_sign_in(&GatewaySignIn {
                            client_id: "cid-own".into(),
                            refresh_token: Secret::new(&rt),
                        })
                        .expect("set_sign_in");
                    expected_rt = Some(rt);
                }
                SecretOp::OAuthConsumeBeforeRefresh {
                    crash_or_token_sent,
                    next_tok,
                } => {
                    // Mirrors `AccountService::access`: consume local refresh token BEFORE network exchange.
                    if expected_rt.is_some() && (!instance_blind_cold_start || !keyring.is_locked()) {
                        note_mutation(
                            &mut expected_key,
                            &mut expected_key_source,
                            &mut expected_rt,
                            &mut revoked_rts,
                            keyring.is_locked(),
                            &mut instance_blind_cold_start,
                            &mut instance_unreconciled_blind,
                            &mut readable_when_locked,
                        );
                        let old_rt = expected_rt.take().unwrap();
                        store.clear_account(false).expect("pre-refresh consume");
                        if crash_or_token_sent {
                            // Simulated crash or gateway rejection after `token_sent == true`:
                            // old_rt is permanently consumed and MUST NEVER be resurrected!
                            revoked_rts.push(old_rt);
                        } else {
                            // Renewal succeeded -> rotate to brand-new refresh token.
                            revoked_rts.push(old_rt);
                            let fresh_rt = format!("rt_rotated_{next_tok}_{}", revoked_rts.len());
                            store
                                .set_sign_in(&GatewaySignIn {
                                    client_id: "cid-own".into(),
                                    refresh_token: Secret::new(&fresh_rt),
                                })
                                .expect("save rotated refresh token");
                            expected_rt = Some(fresh_rt);
                        }
                    }
                }
                SecretOp::ClearAccount { clear_app_key } => {
                    note_mutation(
                        &mut expected_key,
                        &mut expected_key_source,
                        &mut expected_rt,
                        &mut revoked_rts,
                        keyring.is_locked(),
                        &mut instance_blind_cold_start,
                        &mut instance_unreconciled_blind,
                        &mut readable_when_locked,
                    );
                    if let Some(old_rt) = expected_rt.take() {
                        revoked_rts.push(old_rt);
                    }
                    if clear_app_key && expected_key_source == Some("app") {
                        expected_key = None;
                        expected_key_source = None;
                    }
                    store.clear_account(clear_app_key).expect("clear_account");
                }
                SecretOp::ReadState => {
                    if !keyring.is_locked() && instance_blind_cold_start {
                        // Trigger initial load if unlocked before first read; if already loaded blind,
                        // only a reopen or write re-reads keychain (`STO-017`).
                        if keyring.instance_load_reads() == 0 {
                            instance_blind_cold_start = false;
                            readable_when_locked = true;
                        }
                    }
                    if (!keyring.is_locked() && !instance_blind_cold_start) || readable_when_locked {
                        prop_assert_eq!(store.get_api_key().unwrap(), expected_key.clone());
                        let got_rt = store
                            .get_sign_in()
                            .unwrap()
                            .map(|s| s.refresh_token.expose().to_string());
                        prop_assert_eq!(got_rt, expected_rt.clone());
                    }
                }
                SecretOp::SetKeychainLocked(locked) => {
                    keyring.set_locked(locked);
                }
                SecretOp::PeerBuildMutate { key, rt } => {
                    if !keyring.is_locked() {
                        peer_gen += 1;
                        let k_str = key.map(|n| format!("sk-peer-{n}"));
                        let r_str = rt.map(|n| format!("rt-peer-{n}"));
                        keyring.mutate_peer_slot(
                            peer_origin,
                            k_str.as_deref(),
                            r_str.as_deref(),
                            peer_gen,
                        );
                        expected_peer = Some((k_str, r_str, peer_gen));
                    }
                }
                SecretOp::SimulateRestartWithStaleTmp => {
                    // Leave a simulated crash `.noexp_secret.tmp` file and construct a new instance.
                    fs::write(&tmp_path, "corrupt-crash-leftover").expect("write stale tmp");
                    keyring.reset_instance_load_reads();
                    store = KeyringSecretStore::with_provider(
                        "ai.noexp.workspace",
                        "gateway_api_key",
                        fb_path.clone(),
                        Arc::clone(&keyring) as Arc<dyn KeyringProvider>,
                    );
                    // On cold start while locked, data is only readable if `.noexp_secret` exists on disk.
                    readable_when_locked = fb_path.exists();
                    instance_blind_cold_start = keyring.is_locked() && !fb_path.exists();
                    if !keyring.is_locked() {
                        instance_unreconciled_blind = false;
                        if let Ok(Some(rec)) = store.slot_record(GATEWAY_ORIGIN) {
                            prop_assert!(
                                rec.generation >= last_seen_own_gen,
                                "SlotRecord generation regressed across restart: {} < {}",
                                rec.generation,
                                last_seen_own_gen
                            );
                            last_seen_own_gen = rec.generation;
                        }
                    }
                }
            }

            // Invariant 1: Single initial OS keychain read ceiling (`<= 1`) per store instance!
            prop_assert!(
                keyring.instance_load_reads() <= 1,
                "STO-017 violated: initial load reads = {}",
                keyring.instance_load_reads()
            );

            // Invariant 2: Atomic `0600` permissions on `.noexp_secret` whenever it exists on Unix.
            #[cfg(unix)]
            if fb_path.exists() {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&fb_path).unwrap().permissions().mode() & 0o777;
                prop_assert_eq!(mode, 0o600, ".noexp_secret must strictly keep 0600 mode");
                // Fallback file only stores THIS build's slot, never the peer build's key.
                let fb_raw = fs::read_to_string(&fb_path).unwrap();
                prop_assert!(
                    !fb_raw.contains("sk-peer-") && !fb_raw.contains("rt-peer-"),
                    "fallback file leaked peer slot secret: {fb_raw}"
                );
            }

            // Invariant 3: Monotonic generation & zero resurrection of revoked/consumed refresh tokens.
            if (!keyring.is_locked() && !instance_blind_cold_start) || readable_when_locked {
                if let Ok(Some(rec)) = store.slot_record(GATEWAY_ORIGIN) {
                    if !keyring.is_locked() && !instance_blind_cold_start && !instance_unreconciled_blind {
                        prop_assert!(
                            rec.generation >= last_seen_own_gen,
                            "generation regressed: {} < {}",
                            rec.generation,
                            last_seen_own_gen
                        );
                        last_seen_own_gen = rec.generation;
                    }
                    if let Some(slot) = &rec.value {
                        if let Some(oauth) = &slot.oauth {
                            let live_rt = oauth.refresh_token.expose();
                            prop_assert!(
                                !revoked_rts.iter().any(|old| old == live_rt),
                                "CE-04 violated: revoked/consumed refresh token `{live_rt}` resurrected!"
                            );
                        }
                    }
                }
            }

            // Invariant 4: Official/Gray peer slot in keychain is never clobbered or leaked.
            if let Some((ref pk, ref prt, pgen)) = expected_peer {
                let actual_peer = keyring.read_peer_slot(peer_origin);
                prop_assert_eq!(
                    actual_peer,
                    Some((pk.clone(), prt.clone(), pgen)),
                    "peer build slot `{}` was clobbered in shared keychain entry",
                    peer_origin
                );
            }
        }

        // Final unlock & reconciliation barrier: unlock keychain, reopen store, verify full convergence!
        keyring.set_locked(false);
        keyring.reset_instance_load_reads();
        store = KeyringSecretStore::with_provider(
            "ai.noexp.workspace",
            "gateway_api_key",
            fb_path.clone(),
            Arc::clone(&keyring) as Arc<dyn KeyringProvider>,
        );
        let final_key = store.get_api_key().expect("final get_api_key after unlock");
        prop_assert_eq!(final_key, expected_key);
        let final_rt = store
            .get_sign_in()
            .expect("final get_sign_in after unlock")
            .map(|s| s.refresh_token.expose().to_string());
        prop_assert_eq!(final_rt.clone(), expected_rt);
        if let Some(ref rt) = final_rt {
            prop_assert!(!revoked_rts.contains(rt));
        }
        if let Ok(Some(rec)) = store.slot_record(GATEWAY_ORIGIN) {
            prop_assert!(
                rec.generation >= last_seen_own_gen,
                "final reconciled generation regressed: {} < {}",
                rec.generation,
                last_seen_own_gen
            );
        }
        prop_assert!(keyring.instance_load_reads() <= 1);
        prop_assert!(!fb_path.exists(), "fallback .noexp_secret must be retired on unlocked load");
        prop_assert!(!tmp_path.exists(), "stale .tmp file must be cleaned on keychain load");
        if let Some(raw) = keyring.raw_entry() {
            let dbg = format!("{:?}", store.get_sign_in());
            prop_assert!(!dbg.contains("rt_own_") && !dbg.contains("rt_rotated_"), "Debug output leaked refresh token");
            let _parsed: Value = serde_json::from_str(&raw).expect("valid v1 JSON in keychain");
        }
    }
}

#[cfg(unix)]
#[test]
fn fallback_secret_file_never_writes_through_symlink_target() {
    let dir = tempdir().expect("tempdir");
    let victim = dir.path().join("victim.txt");
    fs::write(&victim, "original-victim-bytes").unwrap();
    let fb_path = dir.path().join(".noexp_secret");
    std::os::unix::fs::symlink(&victim, &fb_path).unwrap();

    let keyring = FaultInjectingKeyring::new();
    keyring.set_locked(true);
    let store = KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "gateway_api_key",
        fb_path.clone(),
        keyring,
    );
    store
        .set_api_key("sk-atomic-replace-only-9999")
        .expect("atomic rename replaces symlink");

    assert_eq!(
        fs::read_to_string(&victim).unwrap(),
        "original-victim-bytes",
        "symlink target must never be overwritten"
    );
    assert!(
        !fs::symlink_metadata(&fb_path)
            .unwrap()
            .file_type()
            .is_symlink(),
        "fallback path must now be an independent regular 0600 file"
    );
}
