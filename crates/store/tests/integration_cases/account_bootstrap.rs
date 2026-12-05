//! 职责：`crates/store` 集成测试用例模块 `account_bootstrap`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! NC-CL-06: device identity and App Key use the real temporary secret file and SQLite.
use kernel::{Secret, GATEWAY_ORIGIN};
use serde_json::{json, Value};
use store::{GatewaySignIn, SecretBackendMode, SqliteStore};

fn open(path: &std::path::Path) -> SqliteStore {
    SqliteStore::open_with_secret_mode(path, SecretBackendMode::File).unwrap()
}

#[test]
fn device_identity_survives_reopen_signout_and_key_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let store = open(&path);
    let device = store.ensure_gateway_device_id().unwrap();
    assert_eq!(device.len(), 22);
    assert!(device
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    store
        .save_gateway_app_key(&Secret::new("sk-test-app-first"))
        .unwrap();
    store
        .save_gateway_sign_in(&GatewaySignIn {
            client_id: "public-test-client".into(),
            refresh_token: Secret::new("app_rt_test_first"),
        })
        .unwrap();
    assert_eq!(store.gateway_key_source().unwrap().as_deref(), Some("app"));
    store.clear_gateway_account(true).unwrap();
    assert!(store.gateway_sign_in().unwrap().is_none());
    assert!(!store.get_config().unwrap().has_api_key);
    assert_eq!(store.ensure_gateway_device_id().unwrap(), device);
    drop(store);
    let reopened = open(&path);
    assert_eq!(reopened.ensure_gateway_device_id().unwrap(), device);
    let other = tempfile::tempdir().unwrap();
    assert_ne!(
        open(&other.path().join("other.db"))
            .ensure_gateway_device_id()
            .unwrap(),
        device
    );
}

#[test]
fn app_key_and_signout_preserve_unknown_fields_other_slots_and_manual_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let file = dir.path().join(".noexp_secret");
    let other = "https://other.example";
    std::fs::write(
        &file,
        json!({"v":1,"extra":"root", "gateways":{
            GATEWAY_ORIGIN:{"api_key":"sk-test-manual", "key_source":"manual", "extra":"slot"},
            other:{"api_key":"sk-other-test", "key_source":"manual", "device_id":"abcdefghijklmnop"}
        }})
        .to_string(),
    )
    .unwrap();
    let store = open(&path);
    let device = store.ensure_gateway_device_id().unwrap();
    store
        .save_gateway_app_key(&Secret::new("sk-test-device-key"))
        .unwrap();
    assert_eq!(store.get_config().unwrap().api_key, "sk-test-device-key");
    store
        .save_gateway_sign_in(&GatewaySignIn {
            client_id: "client".into(),
            refresh_token: Secret::new("app_rt_test_saved"),
        })
        .unwrap();
    store.clear_gateway_account(false).unwrap();
    assert!(store.gateway_sign_in().unwrap().is_none());
    assert_eq!(store.gateway_key_source().unwrap().as_deref(), Some("app"));
    let config = store.get_config().unwrap();
    store
        .save_config(&kernel::GlobalConfig {
            api_key: "sk-new-manual-test".into(),
            ..config
        })
        .unwrap();
    store.clear_gateway_account(true).unwrap();
    assert_eq!(store.get_config().unwrap().api_key, "sk-new-manual-test");
    assert_eq!(
        store.gateway_key_source().unwrap().as_deref(),
        Some("manual")
    );
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(raw["extra"], "root");
    assert_eq!(raw["gateways"][GATEWAY_ORIGIN]["extra"], "slot");
    assert_eq!(raw["gateways"][GATEWAY_ORIGIN]["device_id"], device);
    assert_eq!(raw["gateways"][other]["api_key"], "sk-other-test");
    assert!(!std::fs::read(&path)
        .unwrap()
        .windows(b"sk-new-manual-test".len())
        .any(|w| w == b"sk-new-manual-test"));
}

#[test]
fn malformed_saved_identity_is_reported_without_overwriting_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let file = dir.path().join(".noexp_secret");
    let raw = json!({"v":1,"gateways":{GATEWAY_ORIGIN:{"device_id":"bad id!"}}}).to_string();
    std::fs::write(&file, &raw).unwrap();
    assert_eq!(
        open(&path).ensure_gateway_device_id().unwrap_err().code(),
        "STO-026"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), raw);
}

#[test]
fn concurrent_device_setup_keeps_one_persisted_identity() {
    let dir = tempfile::tempdir().unwrap();
    let store = std::sync::Arc::new(open(&dir.path().join("state.db")));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(12));
    let workers: Vec<_> = (0..12)
        .map(|_| {
            let store = std::sync::Arc::clone(&store);
            let barrier = std::sync::Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                store.ensure_gateway_device_id().unwrap()
            })
        })
        .collect();
    let ids: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    assert!(ids.iter().all(|id| id == &ids[0]));
    assert_eq!(store.ensure_gateway_device_id().unwrap(), ids[0]);
}

#[test]
fn rejected_app_keys_use_the_manual_key_rules_and_preserve_the_previous_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let store = open(&path);
    let config = store.get_config().unwrap();
    store
        .save_config(&kernel::GlobalConfig {
            api_key: "sk-original-manual-test".into(),
            ..config
        })
        .unwrap();
    let file = dir.path().join(".noexp_secret");
    let before = std::fs::read(&file).unwrap();
    for (key, code) in [
        ("sk-test\nsecret".to_string(), "CFG-002"),
        ("sk-test\u{2003}secret".into(), "CFG-002"),
        (format!("sk-{}", "x".repeat(254)), "CFG-003"),
    ] {
        assert_eq!(
            store
                .save_gateway_app_key(&Secret::new(key))
                .unwrap_err()
                .code(),
            code
        );
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(
            store.get_config().unwrap().api_key,
            "sk-original-manual-test"
        );
        assert_eq!(
            store.gateway_key_source().unwrap().as_deref(),
            Some("manual")
        );
    }
}

#[test]
fn successful_app_key_replaces_a_migrated_gateway_key_and_becomes_usable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let store = open(&path);
    rusqlite::Connection::open(&path).unwrap().execute(
        "UPDATE global_config SET gateway_key_needs_replacement=1, gateway_migration_notice=1 WHERE id=1", [],
    ).unwrap();
    store
        .save_gateway_app_key(&Secret::new("sk-test-migrated-app-key"))
        .unwrap();
    let config = store.get_config().unwrap();
    assert!(config.has_api_key);
    assert_eq!(config.api_key, "sk-test-migrated-app-key");
    assert!(config.gateway_migration_notice);
    drop(store);
    assert!(open(&path).get_config().unwrap().has_api_key);
}

#[test]
fn fresh_profile_uses_yolo_and_reopening_preserves_the_saved_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first-run.db");
    let store = open(&path);
    assert_eq!(
        store.get_config().unwrap().default_permission_mode,
        kernel::PermissionMode::Yolo
    );
    assert_eq!(
        store
            .create_conversation(None, None, None)
            .unwrap()
            .permission_mode,
        kernel::PermissionMode::Yolo
    );
    let mut config = store.get_config().unwrap();
    config.default_permission_mode = kernel::PermissionMode::Collaborate;
    store.save_config(&config).unwrap();
    drop(store);
    let reopened = open(&path);
    assert_eq!(
        reopened.get_config().unwrap().default_permission_mode,
        kernel::PermissionMode::Collaborate
    );
    assert_eq!(
        reopened
            .create_conversation(None, None, None)
            .unwrap()
            .permission_mode,
        kernel::PermissionMode::Collaborate
    );
}
