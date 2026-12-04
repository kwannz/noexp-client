//! 职责：`crates/store` 集成测试用例模块 `gray_gateway`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! NC-CL-01 / ADR-016: the gateway is fixed at compile time. Run under the gray build with
//! `cargo test -p store --features kernel/gray-gateway`; the official build runs it too.
use kernel::{DEFAULT_GATEWAY_URL, GATEWAY_IS_GRAY};
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use store::{KeyringProvider, KeyringSecretStore, SecretBackendMode, SqliteStore};

/// The URL a build that is *not* this one wrote into `global_config.gateway_base_url`.
fn other_build_gateway_url() -> &'static str {
    if GATEWAY_IS_GRAY {
        "https://ai.noexp.net/v1"
    } else {
        "https://pro.noexp.net/v1"
    }
}

#[test]
fn config_reports_this_builds_gateway_even_when_the_row_came_from_the_other_build() {
    let dir = tempfile::tempdir().expect("temporary data directory");
    let db = dir.path().join("state.sqlite3");
    let app = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("open");
    drop(app);
    let raw = Connection::open(&db).expect("raw sqlite");
    raw.execute(
        "UPDATE global_config SET gateway_base_url=?1, global_user_rules='kept rules' WHERE id=1",
        [other_build_gateway_url()],
    )
    .expect("row written by the other build");
    drop(raw);

    let app = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
    let cfg = app.get_config().expect("config");
    assert_eq!(cfg.gateway_base_url, DEFAULT_GATEWAY_URL);
    assert_eq!(cfg.gateway_gray, GATEWAY_IS_GRAY);
    assert_eq!(cfg.global_user_rules, "kept rules");
    let expected_host = if GATEWAY_IS_GRAY {
        "pro.noexp.net"
    } else {
        "ai.noexp.net"
    };
    assert_eq!(cfg.gateway_base_url, format!("https://{expected_host}/v1"));

    // Saving what was just read round-trips; nothing is migrated or rewritten by hand.
    let saved = app
        .save_config(&kernel::GlobalConfig {
            global_user_rules: "edited".into(),
            ..cfg
        })
        .expect("save round-trips under this build");
    assert_eq!(saved.gateway_base_url, DEFAULT_GATEWAY_URL);
    assert_eq!(saved.gateway_gray, GATEWAY_IS_GRAY);
    assert_eq!(
        app.get_config().expect("reread").global_user_rules,
        "edited"
    );

    // The other build's gateway is still refused as a saved value.
    let refused = app.save_config(&kernel::GlobalConfig {
        gateway_base_url: other_build_gateway_url().into(),
        ..saved
    });
    assert!(refused.is_err(), "a build only accepts its own gateway");
}

#[test]
fn gateway_gray_is_never_taken_from_client_input() {
    let parsed: kernel::GlobalConfig = serde_json::from_value(serde_json::json!({
        "gatewayBaseUrl": DEFAULT_GATEWAY_URL, "globalUserRules": "",
        "defaultModel": kernel::DEFAULT_MODEL_ID, "maxSelfHealRetries": 2,
        "gatewayGray": !GATEWAY_IS_GRAY,
    }))
    .expect("config json");
    assert!(
        !parsed.gateway_gray,
        "gatewayGray is read-only and ignored on input"
    );
}

#[test]
fn gray_and_official_builds_keep_separate_default_data_directories_and_locks() {
    // Only resolves paths; nothing is created in the real application data directory.
    let dir = store::InstanceLock::default_data_dir();
    let expected = if GATEWAY_IS_GRAY {
        "ai.noexp.workspace.gray"
    } else {
        "ai.noexp.workspace"
    };
    assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some(expected));
    assert_eq!(
        dir.file_name().and_then(|n| n.to_str()),
        Some(kernel::APP_IDENTIFIER)
    );
    assert_eq!(
        store::InstanceLock::default_db_path().parent(),
        Some(dir.as_path())
    );
}

/// The single keychain entry, held in memory: tests never reach the user's real keychain.
#[derive(Default)]
struct Keychain {
    entries: Mutex<HashMap<(String, String), String>>,
}

impl KeyringProvider for Keychain {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        let key = (service.to_string(), account.to_string());
        Ok(self.entries.lock().unwrap().get(&key).cloned())
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        let key = (service.to_string(), account.to_string());
        self.entries.lock().unwrap().insert(key, secret.to_string());
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        let key = (service.to_string(), account.to_string());
        self.entries.lock().unwrap().remove(&key);
        Ok(())
    }
}

#[test]
fn both_builds_keep_their_key_in_their_own_slot_of_the_single_keychain_entry() {
    let other_origin = other_build_gateway_url().trim_end_matches("/v1");
    let keychain = Arc::new(Keychain::default());
    keychain
        .set_password(
            "ai.noexp.workspace",
            "gateway_api_key",
            &serde_json::json!({"v": 1, "gateways": {other_origin: {"api_key": "sk-other-build"}}})
                .to_string(),
        )
        .unwrap();
    let dir = tempfile::tempdir().expect("temporary data directory");
    let db = dir.path().join("state.sqlite3");
    let secrets = Arc::new(KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "gateway_api_key",
        dir.path().join(".noexp_secret"),
        Arc::clone(&keychain) as Arc<dyn KeyringProvider>,
    ));
    let app = SqliteStore::open_with_secret_backend(&db, secrets).expect("open");
    let cfg = app.get_config().expect("config");
    assert!(
        !cfg.has_api_key,
        "the other build's key is never this build's"
    );

    let saved = app
        .save_config(&kernel::GlobalConfig {
            api_key: "sk-this-build".into(),
            ..cfg
        })
        .expect("save key");
    assert!(saved.has_api_key);
    assert!(
        !saved.keychain_degraded,
        "a working keychain is not degraded"
    );
    assert!(
        !dir.path().join(".noexp_secret").exists(),
        "no secret file while the keychain works"
    );
    let entries = keychain.entries.lock().unwrap().clone();
    assert_eq!(entries.len(), 1, "one keychain entry for both builds");
    let document: serde_json::Value =
        serde_json::from_str(entries.values().next().unwrap()).unwrap();
    assert_eq!(document["v"], 1);
    assert_eq!(
        document["gateways"][other_origin],
        serde_json::json!({"api_key": "sk-other-build"})
    );
    assert_eq!(
        document["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert_eq!(
        document["gateways"][kernel::GATEWAY_ORIGIN]["key_source"],
        "manual"
    );
    assert_eq!(
        document["gateways"][kernel::GATEWAY_ORIGIN]["generation"],
        1
    );
    assert!(
        document["gateways"][kernel::GATEWAY_ORIGIN]["updated_at_ms"]
            .as_i64()
            .unwrap()
            > 0
    );
}
