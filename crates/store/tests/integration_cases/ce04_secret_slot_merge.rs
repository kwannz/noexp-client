//! 职责：验证 CE-04 在唯一文件后端的多实例代际、HLC、槽隔离与消费墓碑保证。
//! 边界与依赖：只调用真实 SecretStore 并读写独立临时目录；并发线程分别创建自己的持久化实例。
//! 核心不变量：写前重读磁盘，旧实例不能复活已吊销令牌；独立字段更新不丢失，其他构建槽保持原值。

use kernel::{Secret, GATEWAY_ORIGIN};
use std::collections::HashSet;
use std::sync::{Arc, Barrier};
use store::{GatewaySignIn, SecretBackendMode, SecretStore};

#[path = "../support/secret_files.rs"]
mod secret_files;

struct SplitMix64(u64);
impl SplitMix64 {
    fn next(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((value ^ (value >> 31)) % limit as u64) as usize
    }
}

fn open(path: &std::path::Path) -> SecretStore {
    SecretStore::for_db_path_with_mode(path, SecretBackendMode::File).unwrap()
}
fn sign_in(token: &str) -> GatewaySignIn {
    GatewaySignIn {
        client_id: "ce04-file-client".into(),
        refresh_token: Secret::new(token),
    }
}
fn refresh_token(store: &SecretStore) -> Option<String> {
    store
        .get_sign_in()
        .unwrap()
        .map(|value| value.refresh_token.expose().to_owned())
}
fn other_origin() -> &'static str {
    if kernel::GATEWAY_IS_GRAY {
        kernel::OFFICIAL_GATEWAY_ORIGIN
    } else {
        "https://pro.noexp.net"
    }
}

#[test]
fn ce04_other_instance_update_preserves_new_sign_in_and_never_wipes_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    let old = open(&db);
    old.set_sign_in(&sign_in("old-refresh")).unwrap();
    old.set_api_key("old-key").unwrap();
    let writer = open(&db);
    writer.set_sign_in(&sign_in("new-refresh")).unwrap();
    writer.set_app_key(&Secret::new("new-app-key")).unwrap();
    let before = writer.slot_record(GATEWAY_ORIGIN).unwrap().unwrap();
    assert!(!old.ensure_device_id().unwrap().is_empty());
    for instance in [&old, &writer, &open(&db)] {
        assert_eq!(refresh_token(instance).as_deref(), Some("new-refresh"));
        assert_eq!(
            instance.get_api_key().unwrap().as_deref(),
            Some("new-app-key")
        );
        assert_eq!(instance.key_source().unwrap().as_deref(), Some("app"));
        let record = instance.slot_record(GATEWAY_ORIGIN).unwrap().unwrap();
        assert!(record.generation > before.generation);
        assert!(record.updated_at_ms > before.updated_at_ms);
    }
}

#[test]
fn ce04_revoked_or_consumed_refresh_token_is_never_resurrected_by_stale_instance_or_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    let stale = open(&db);
    stale.set_sign_in(&sign_in("consumed-v1")).unwrap();
    assert_eq!(refresh_token(&stale).as_deref(), Some("consumed-v1"));
    let writer = open(&db);
    writer.clear_account(true).unwrap();
    let tombstone = writer.slot_record(GATEWAY_ORIGIN).unwrap().unwrap();
    assert!(tombstone.value.is_none());
    stale.set_api_key("new-manual-key").unwrap();
    stale.ensure_device_id().unwrap();
    assert_eq!(refresh_token(&stale), None);
    assert_eq!(refresh_token(&open(&db)), None);
    assert!(
        stale
            .slot_record(GATEWAY_ORIGIN)
            .unwrap()
            .unwrap()
            .generation
            > tombstone.generation
    );

    stale.set_sign_in(&sign_in("rotated-v2")).unwrap();
    assert_eq!(refresh_token(&writer).as_deref(), Some("rotated-v2"));
    stale.set_sign_in(&sign_in("rotated-v3")).unwrap();
    writer.set_api_key("other-key-update").unwrap();
    assert_eq!(refresh_token(&open(&db)).as_deref(), Some("rotated-v3"));
}

#[test]
fn property_file_backend_monotonic_generations_and_non_resurrection() {
    for seed in 0..64 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let mut store = open(&db);
        let mut rng = SplitMix64(seed ^ 0xCE04_F11E);
        let mut key = None;
        let mut source = None;
        let mut token = None;
        let mut retired = HashSet::new();
        let mut generation = 0;
        let mut timestamp = 0;
        for step in 0..32 {
            match rng.next(7) {
                0 => {
                    let value = format!("manual-{seed}-{step}");
                    store.set_api_key(&value).unwrap();
                    key = Some(value);
                    source = Some("manual");
                }
                1 => {
                    let value = format!("app-{seed}-{step}");
                    store.set_app_key(&Secret::new(&value)).unwrap();
                    key = Some(value);
                    source = Some("app");
                }
                2 => {
                    store.delete_api_key().unwrap();
                    key = None;
                    source = None;
                }
                3 => {
                    if let Some(old) = token.take() {
                        retired.insert(old);
                    }
                    let value = format!("refresh-{seed}-{step}");
                    store.set_sign_in(&sign_in(&value)).unwrap();
                    token = Some(value);
                }
                4 => {
                    let clear_app = rng.next(2) == 1;
                    if let Some(old) = token.take() {
                        retired.insert(old);
                    }
                    store.clear_account(clear_app).unwrap();
                    if clear_app && source == Some("app") {
                        key = None;
                        source = None;
                    }
                }
                5 => {
                    assert!(!store.ensure_device_id().unwrap().is_empty());
                }
                _ => store = open(&db),
            }
            assert_eq!(store.get_api_key().unwrap(), key);
            assert_eq!(store.key_source().unwrap().as_deref(), source);
            let actual = refresh_token(&store);
            assert_eq!(actual, token);
            if let Some(value) = actual {
                assert!(!retired.contains(&value));
            }
            if let Some(record) = store.slot_record(GATEWAY_ORIGIN).unwrap() {
                assert!(record.generation >= generation);
                assert!(record.updated_at_ms >= timestamp);
                generation = record.generation;
                timestamp = record.updated_at_ms;
            }
            #[cfg(unix)]
            if store.secret_path().exists() {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(store.secret_path())
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
            }
        }
    }
}

#[test]
fn property_randomized_file_instances_preserve_independent_fields_and_slots() {
    for seed in 0..64 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let file = dir.path().join(".noexp_secret");
        let peer =
            serde_json::json!({"api_key": "peer-build-key", "generation": 19, "updated_at_ms": 23});
        secret_files::write_document(
            &file,
            &serde_json::json!({"v": 1, "gateways": {other_origin(): peer.clone()}}),
        );
        let rounds = 1 + SplitMix64(seed ^ 0xCE04_A11C).next(8);
        let start = Arc::new(Barrier::new(2));
        std::thread::scope(|scope| {
            let gate = Arc::clone(&start);
            let db_ref = &db;
            scope.spawn(move || {
                let writer = open(db_ref);
                gate.wait();
                for n in 0..rounds {
                    writer.set_api_key(&format!("key-{seed}-{n}")).unwrap();
                }
            });
            scope.spawn(|| {
                let writer = open(&db);
                start.wait();
                for n in 0..rounds {
                    writer
                        .set_sign_in(&sign_in(&format!("token-{seed}-{n}")))
                        .unwrap();
                }
            });
        });
        let final_store = open(&db);
        assert_eq!(
            final_store.get_api_key().unwrap(),
            Some(format!("key-{seed}-{}", rounds - 1))
        );
        assert_eq!(
            refresh_token(&final_store),
            Some(format!("token-{seed}-{}", rounds - 1))
        );
        assert_eq!(
            final_store
                .slot_record(GATEWAY_ORIGIN)
                .unwrap()
                .unwrap()
                .generation,
            2 * rounds as u64
        );
        assert_eq!(
            secret_files::read_document(&file)["gateways"][other_origin()],
            peer
        );
    }
}
