// 职责：复现并回归验证 CE-04（系统钥匙串解锁吸收 `.noexp_secret` 时按槽位单调代际号合并，杜绝抹除降级期登录态或复活已吊销/已消费令牌）。
// 边界与依赖：仅通过 `store` 公共接口（`KeyringSecretStore`、`KeyringProvider`、`SecretBackend`、`SlotRecord`）与临时目录文件测试。
// 核心不变量/约束：零真实系统钥匙串读写；合并严格取最高 `(generation, updated_at_ms)`，墓碑代际绝不回退，高并发随机交错状态机下永不复活已淘汰凭据。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{Secret, GATEWAY_ORIGIN};
use store::{GatewaySignIn, KeyringProvider, KeyringSecretStore, SecretBackend, SecretBackendMode};

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper_exclusive: usize) -> usize {
        (self.next_u64() as usize) % upper_exclusive
    }
}

#[derive(Default)]
struct ToggleKeychain {
    entries: Mutex<HashMap<(String, String), String>>,
    locked_reads: AtomicBool,
    locked_writes: AtomicBool,
    load_reads: AtomicUsize,
}

impl ToggleKeychain {
    fn set_raw(&self, value: &str) {
        self.entries.lock().unwrap().insert(
            (
                store::secrets::KEYRING_SERVICE.to_string(),
                store::secrets::DEFAULT_KEYRING_ACCOUNT.to_string(),
            ),
            value.to_string(),
        );
    }

    fn get_raw(&self) -> Option<String> {
        self.entries
            .lock()
            .unwrap()
            .get(&(
                store::secrets::KEYRING_SERVICE.to_string(),
                store::secrets::DEFAULT_KEYRING_ACCOUNT.to_string(),
            ))
            .cloned()
    }
}

impl KeyringProvider for ToggleKeychain {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        self.load_reads.fetch_add(1, Ordering::SeqCst);
        if self.locked_reads.load(Ordering::SeqCst) {
            return Err("OS keychain locked".into());
        }
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn get_password_before_write(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<String>, String> {
        if self.locked_reads.load(Ordering::SeqCst) {
            return Err("OS keychain locked before write".into());
        }
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        if self.locked_writes.load(Ordering::SeqCst) {
            return Err("OS keychain write locked".into());
        }
        self.entries.lock().unwrap().insert(
            (service.to_string(), account.to_string()),
            secret.to_string(),
        );
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        if self.locked_writes.load(Ordering::SeqCst) {
            return Err("OS keychain delete locked".into());
        }
        self.entries
            .lock()
            .unwrap()
            .remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

fn sign_in(token: &str) -> GatewaySignIn {
    GatewaySignIn {
        client_id: "noexp-desktop-client".into(),
        refresh_token: Secret::new(token),
    }
}

fn other_gateway_origin() -> &'static str {
    if kernel::GATEWAY_IS_GRAY {
        kernel::OFFICIAL_GATEWAY_ORIGIN
    } else {
        "https://pro.noexp.net"
    }
}

/// CE-04 Reproduction A: When OS keychain starts locked, user signs in during degraded mode
/// (persisted in `.noexp_secret`), and OS keychain subsequently unlocks during the same run,
/// `update_slot` (e.g. `ensure_device_id` or `set_api_key`) MUST absorb `.noexp_secret` by slot
/// generation instead of overwriting from the stale keychain snapshot and deleting `.noexp_secret`.
#[test]
fn ce04_unlock_during_update_slot_preserves_degraded_sign_in_and_never_wipes_credentials() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fallback_path = dir.path().join(store::secrets::FALLBACK_SECRET_FILE_NAME);
    let keychain = Arc::new(ToggleKeychain::default());
    keychain.set_raw(
        &serde_json::json!({
            "v": 1,
            "gateways": {
                GATEWAY_ORIGIN: {"api_key": "sk-stale-keychain", "key_source": "manual"}
            }
        })
        .to_string(),
    );
    keychain.locked_reads.store(true, Ordering::SeqCst);

    let store = KeyringSecretStore::with_provider(
        store::secrets::KEYRING_SERVICE,
        store::secrets::DEFAULT_KEYRING_ACCOUNT,
        fallback_path.clone(),
        Arc::clone(&keychain) as Arc<dyn KeyringProvider>,
    );

    // 1. Degraded mode: user signs in and rotates App Key -> saved to `.noexp_secret`.
    store
        .set_sign_in(&sign_in("app_rt_degraded_fresh"))
        .unwrap();
    store
        .set_app_key(&Secret::new("sk-degraded-app-key"))
        .unwrap();
    assert!(store.is_degraded());
    assert!(fallback_path.exists());

    // 2. OS keychain unlocks in the same session, and `ensure_device_id()` triggers `update_slot`.
    keychain.locked_reads.store(false, Ordering::SeqCst);
    let device_id = store.ensure_device_id().unwrap();
    assert!(!device_id.is_empty());
    assert!(!store.is_degraded());
    assert!(!fallback_path.exists(), "fallback retired into keychain");

    // 3. Degraded sign-in and App Key MUST survive both in memory and on a fresh restart!
    let live_signin = store
        .get_sign_in()
        .unwrap()
        .expect("CE-04: degraded sign-in was wiped on keychain unlock!");
    assert_eq!(live_signin.refresh_token.expose(), "app_rt_degraded_fresh");
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-degraded-app-key")
    );
    assert_eq!(store.key_source().unwrap().as_deref(), Some("app"));
    let rec = store
        .slot_record(GATEWAY_ORIGIN)
        .unwrap()
        .expect("slot record");
    assert!(rec.generation >= 3);
    assert!(rec.updated_at_ms > 0);

    let restarted = KeyringSecretStore::with_provider(
        store::secrets::KEYRING_SERVICE,
        store::secrets::DEFAULT_KEYRING_ACCOUNT,
        fallback_path,
        Arc::clone(&keychain) as Arc<dyn KeyringProvider>,
    );
    let persisted_signin = restarted
        .get_sign_in()
        .unwrap()
        .expect("CE-04: degraded sign-in missing from keychain after restart!");
    assert_eq!(
        persisted_signin.refresh_token.expose(),
        "app_rt_degraded_fresh"
    );
    assert_eq!(
        restarted.get_api_key().unwrap().as_deref(),
        Some("sk-degraded-app-key")
    );
}

/// CE-04 Reproduction B: Revoked / consumed refresh tokens in a stale keychain snapshot OR a stale
/// `.noexp_secret` file MUST NEVER be resurrected when merging.
#[test]
fn ce04_revoked_or_consumed_refresh_token_is_never_resurrected_on_unlock_or_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fallback_path = dir.path().join(store::secrets::FALLBACK_SECRET_FILE_NAME);
    let keychain = Arc::new(ToggleKeychain::default());
    {
        let initial = KeyringSecretStore::with_provider(
            store::secrets::KEYRING_SERVICE,
            store::secrets::DEFAULT_KEYRING_ACCOUNT,
            fallback_path.clone(),
            Arc::clone(&keychain) as Arc<dyn KeyringProvider>,
        );
        initial.set_sign_in(&sign_in("app_rt_revoked_v1")).unwrap();
        initial.set_app_key(&Secret::new("sk-revoked-app")).unwrap();
    }

    keychain.locked_reads.store(true, Ordering::SeqCst);
    let session = KeyringSecretStore::with_provider(
        store::secrets::KEYRING_SERVICE,
        store::secrets::DEFAULT_KEYRING_ACCOUNT,
        fallback_path.clone(),
        Arc::clone(&keychain) as Arc<dyn KeyringProvider>,
    );
    session.clear_account(true).unwrap();
    assert!(session.get_sign_in().unwrap().is_none());
    assert_eq!(session.get_api_key().unwrap(), None);

    keychain.locked_reads.store(false, Ordering::SeqCst);
    let _device = session.ensure_device_id().unwrap();
    assert!(
        session.get_sign_in().unwrap().is_none(),
        "CE-04: revoked refresh token resurrected from stale keychain on unlock!"
    );
    assert_eq!(
        session.get_api_key().unwrap(),
        None,
        "CE-04: cleared app key resurrected from stale keychain on unlock!"
    );

    let dir2 = tempfile::tempdir().expect("tempdir2");
    let db2 = dir2.path().join("state.db");
    let fallback2 = dir2.path().join(store::secrets::FALLBACK_SECRET_FILE_NAME);
    let file_store =
        KeyringSecretStore::for_db_path_with_mode(&db2, SecretBackendMode::File).unwrap();
    file_store
        .set_sign_in(&sign_in("app_rt_consumed_gen1"))
        .unwrap();
    let stale_fallback_bytes = std::fs::read_to_string(&fallback2).unwrap();

    let keychain2 = Arc::new(ToggleKeychain::default());
    keychain2.set_raw(&stale_fallback_bytes);
    {
        std::fs::remove_file(&fallback2).unwrap();
        let writer = KeyringSecretStore::with_provider(
            store::secrets::KEYRING_SERVICE,
            store::secrets::DEFAULT_KEYRING_ACCOUNT,
            fallback2.clone(),
            Arc::clone(&keychain2) as Arc<dyn KeyringProvider>,
        );
        writer.set_sign_in(&sign_in("app_rt_rotated_gen2")).unwrap();
    }
    std::fs::write(&fallback2, &stale_fallback_bytes).unwrap();

    let reopened = KeyringSecretStore::with_provider(
        store::secrets::KEYRING_SERVICE,
        store::secrets::DEFAULT_KEYRING_ACCOUNT,
        fallback2.clone(),
        Arc::clone(&keychain2) as Arc<dyn KeyringProvider>,
    );
    let current = reopened.get_sign_in().unwrap().expect("signed in");
    assert_eq!(
        current.refresh_token.expose(),
        "app_rt_rotated_gen2",
        "CE-04: stale fallback file resurrected consumed refresh token over newer keychain generation!"
    );
    assert!(
        !fallback2.exists(),
        "stale fallback file cleaned up after merge"
    );
    assert!(keychain2.get_raw().unwrap().contains("app_rt_rotated_gen2"));
}

#[derive(Default, Clone)]
struct ReferenceModel {
    api_key: Option<String>,
    key_source: Option<String>,
    refresh_token: Option<String>,
}

/// Property 1: Explicit `SecretBackendMode::File` in isolated temp dirs (ZERO OS keychain touches)
/// maintains strictly monotonic `(generation, updated_at_ms)`, exact reference state, `0600` permissions,
/// and non-resurrection across arbitrary operation sequences and process restarts.
#[test]
fn property_file_backend_monotonic_generations_and_non_resurrection() {
    for seed in 0..64_u64 {
        let mut rng = SplitMix64::new(seed.wrapping_mul(0x94D0_49BB_1331_11EB) ^ 0xCE04_F11E);
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("profile.db");
        let fallback_path = dir.path().join(store::secrets::FALLBACK_SECRET_FILE_NAME);
        let mut store =
            KeyringSecretStore::for_db_path_with_mode(&db_path, SecretBackendMode::File).unwrap();
        let mut model = ReferenceModel::default();
        let mut retired_tokens: HashSet<String> = HashSet::new();
        let mut last_gen: u64 = 0;
        let mut last_ts: i64 = 0;

        for step in 0..32_usize {
            match rng.gen_range(7) {
                0 => {
                    let k = format!("sk-manual-{seed}-{step}");
                    store.set_api_key(&k).unwrap();
                    model.api_key = Some(k);
                    model.key_source = Some("manual".into());
                }
                1 => {
                    let k = format!("sk-app-{seed}-{step}");
                    store.set_app_key(&Secret::new(&k)).unwrap();
                    model.api_key = Some(k);
                    model.key_source = Some("app".into());
                }
                2 => {
                    store.delete_api_key().unwrap();
                    model.api_key = None;
                    model.key_source = None;
                }
                3 => {
                    if let Some(prev) = model.refresh_token.take() {
                        retired_tokens.insert(prev);
                    }
                    let tok = format!("app_rt_{seed}_{step}");
                    store.set_sign_in(&sign_in(&tok)).unwrap();
                    model.refresh_token = Some(tok);
                }
                4 => {
                    let clear_app = rng.gen_range(2) == 1;
                    if let Some(prev) = model.refresh_token.take() {
                        retired_tokens.insert(prev);
                    }
                    if clear_app && model.key_source.as_deref() == Some("app") {
                        model.api_key = None;
                        model.key_source = None;
                    }
                    store.clear_account(clear_app).unwrap();
                }
                5 => {
                    let id = store.ensure_device_id().unwrap();
                    assert!(id.len() >= 16);
                }
                _ => {
                    store = KeyringSecretStore::for_db_path_with_mode(
                        &db_path,
                        SecretBackendMode::File,
                    )
                    .unwrap();
                }
            }

            assert_eq!(
                store.get_api_key().unwrap(),
                model.api_key,
                "seed {seed} step {step}"
            );
            assert_eq!(
                store.key_source().unwrap(),
                model.key_source,
                "seed {seed} step {step}"
            );
            let actual_rt = store
                .get_sign_in()
                .unwrap()
                .map(|s| s.refresh_token.expose().to_string());
            assert_eq!(actual_rt, model.refresh_token, "seed {seed} step {step}");
            if let Some(rt) = &actual_rt {
                assert!(
                    !retired_tokens.contains(rt),
                    "seed {seed} step {step}: retired refresh token resurrected"
                );
            }

            if let Some(rec) = store.slot_record(GATEWAY_ORIGIN).unwrap() {
                assert!(
                    rec.generation >= last_gen,
                    "seed {seed} step {step}: generation regressed ({} < {last_gen})",
                    rec.generation
                );
                assert!(
                    rec.updated_at_ms >= last_ts,
                    "seed {seed} step {step}: timestamp regressed ({} < {last_ts})",
                    rec.updated_at_ms
                );
                last_gen = rec.generation;
                last_ts = rec.updated_at_ms;
            }

            #[cfg(unix)]
            if fallback_path.exists() {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&fallback_path)
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o600);
            }
        }
    }
}

/// Property 2: Randomized state-interleaving across controlled `ToggleKeychain` + `.noexp_secret`
/// fallback file (128 seeds × 25 steps = 3,200 interleaved transitions; ZERO real OS keychain access).
/// Exercises arbitrary interleavings of read-locks, write-locks, unlocks, sign-in rotations, revocations,
/// concurrent other-build slot updates, stale fallback replay attempts, and process restarts.
#[test]
fn property_randomized_keychain_and_fallback_interleavings_preserve_latest_state_and_never_resurrect(
) {
    let other = other_gateway_origin();

    for seed in 0..128_u64 {
        let mut rng = SplitMix64::new(seed.wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ 0xCE04_A11C);
        let dir = tempfile::tempdir().expect("tempdir");
        let fallback_path = dir.path().join(store::secrets::FALLBACK_SECRET_FILE_NAME);
        let keychain = Arc::new(ToggleKeychain::default());
        let mut expected_other_key: Option<String> = None;

        let make_store = |kc: &Arc<ToggleKeychain>| {
            kc.load_reads.store(0, Ordering::SeqCst);
            KeyringSecretStore::with_provider(
                store::secrets::KEYRING_SERVICE,
                store::secrets::DEFAULT_KEYRING_ACCOUNT,
                fallback_path.clone(),
                Arc::clone(kc) as Arc<dyn KeyringProvider>,
            )
        };

        let mut store = make_store(&keychain);
        let mut model = ReferenceModel::default();
        let mut retired_tokens: HashSet<String> = HashSet::new();
        let mut stale_fallback_snapshots: Vec<(u64, String)> = Vec::new();

        for step in 0..25_usize {
            match rng.gen_range(11) {
                0 => {
                    let lock = rng.gen_range(2) == 1;
                    keychain.locked_reads.store(lock, Ordering::SeqCst);
                }
                1 => {
                    let lock = rng.gen_range(2) == 1;
                    keychain.locked_writes.store(lock, Ordering::SeqCst);
                }
                2 => {
                    let k = format!("sk-man-{seed}-{step}");
                    store.set_api_key(&k).unwrap();
                    model.api_key = Some(k);
                    model.key_source = Some("manual".into());
                }
                3 => {
                    let k = format!("sk-app-{seed}-{step}");
                    store.set_app_key(&Secret::new(&k)).unwrap();
                    model.api_key = Some(k);
                    model.key_source = Some("app".into());
                }
                4 => {
                    store.delete_api_key().unwrap();
                    model.api_key = None;
                    model.key_source = None;
                }
                5 => {
                    if let Some(prev) = model.refresh_token.take() {
                        retired_tokens.insert(prev);
                    }
                    let tok = format!("app_rt_{seed}_{step}");
                    store.set_sign_in(&sign_in(&tok)).unwrap();
                    model.refresh_token = Some(tok);
                }
                6 => {
                    let clear_app = rng.gen_range(2) == 1;
                    if let Some(prev) = model.refresh_token.take() {
                        retired_tokens.insert(prev);
                    }
                    if clear_app && model.key_source.as_deref() == Some("app") {
                        model.api_key = None;
                        model.key_source = None;
                    }
                    store.clear_account(clear_app).unwrap();
                }
                7 => {
                    let id = store.ensure_device_id().unwrap();
                    assert!(id.len() >= 16);
                }
                8 => {
                    // Concurrent update to `other` build's slot in the shared keychain entry.
                    let other_k = format!("sk-other-{seed}-{step}");
                    let mut root: serde_json::Value = match keychain.get_raw() {
                        Some(raw) => serde_json::from_str(&raw).unwrap(),
                        None => serde_json::json!({"v": 1, "gateways": {}}),
                    };
                    root["gateways"][other] = serde_json::json!({
                        "api_key": other_k,
                        "key_source": "manual",
                        "generation": (step + 1) as u64,
                        "updated_at_ms": 1_700_000_000_000_i64 + (step as i64)
                    });
                    keychain.set_raw(&root.to_string());
                    expected_other_key = Some(other_k);
                }
                9 => {
                    // Simulate process restart. If keychain is currently read-locked AND `.noexp_secret`
                    // has not been written yet (because earlier writes went strictly to keychain while
                    // unlocked), unlock reads before restart so the causal state remains observable.
                    if keychain.locked_reads.load(Ordering::SeqCst) && !fallback_path.exists() {
                        keychain.locked_reads.store(false, Ordering::SeqCst);
                    }
                    store = make_store(&keychain);
                }
                _ => {
                    // Replay a genuinely older `.noexp_secret` snapshot when keychain already holds
                    // the current higher generation (simulating failed `remove_fallback_file` earlier).
                    if !keychain.locked_reads.load(Ordering::SeqCst)
                        && !keychain.locked_writes.load(Ordering::SeqCst)
                        && !fallback_path.exists()
                    {
                        if let (Some(kc_raw), Some((snap_gen, snap_bytes))) =
                            (keychain.get_raw(), stale_fallback_snapshots.first())
                        {
                            let kc_json: serde_json::Value = serde_json::from_str(&kc_raw).unwrap();
                            let kc_gen = kc_json["gateways"][GATEWAY_ORIGIN]["generation"]
                                .as_u64()
                                .unwrap_or(0);
                            if kc_gen > *snap_gen {
                                std::fs::write(&fallback_path, snap_bytes).unwrap();
                                store = make_store(&keychain);
                            }
                        }
                    }
                }
            }

            if fallback_path.exists() {
                let raw_fb = std::fs::read_to_string(&fallback_path).unwrap();
                let fb_val: serde_json::Value = serde_json::from_str(&raw_fb).unwrap();
                assert!(
                    fb_val["gateways"].get(other).is_none(),
                    "seed {seed} step {step}: other build's slot leaked into .noexp_secret"
                );
                let is_blind = fb_val["gateways"][GATEWAY_ORIGIN]["blind_degraded"]
                    .as_bool()
                    .unwrap_or(false);
                if !is_blind {
                    if let Some(g) = fb_val["gateways"][GATEWAY_ORIGIN]["generation"].as_u64() {
                        stale_fallback_snapshots.push((g, raw_fb));
                    }
                }
            }

            assert_eq!(
                store.get_api_key().unwrap(),
                model.api_key,
                "seed {seed} step {step}: api_key mismatch"
            );
            assert_eq!(
                store.key_source().unwrap(),
                model.key_source,
                "seed {seed} step {step}: key_source mismatch"
            );
            let actual_rt = store
                .get_sign_in()
                .unwrap()
                .map(|s| s.refresh_token.expose().to_string());
            assert_eq!(
                actual_rt, model.refresh_token,
                "seed {seed} step {step}: sign_in mismatch"
            );
            if let Some(rt) = &actual_rt {
                assert!(
                    !retired_tokens.contains(rt),
                    "seed {seed} step {step}: consumed/revoked token {rt} resurrected!"
                );
            }
            assert!(
                keychain.load_reads.load(Ordering::SeqCst) <= 1,
                "seed {seed} step {step}: STO-017 single-read invariant violated"
            );

            if let Some(expected_other) = &expected_other_key {
                let kc_val: serde_json::Value =
                    serde_json::from_str(&keychain.get_raw().expect("other entry present"))
                        .unwrap();
                assert_eq!(
                    kc_val["gateways"][other]["api_key"].as_str(),
                    Some(expected_other.as_str()),
                    "seed {seed} step {step}: other build's slot overwritten"
                );
            }
        }
    }
}
