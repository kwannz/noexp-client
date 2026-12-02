//! NC-CL-01 / ADR-016: the gateway is fixed at compile time. Run under the gray build with
//! `cargo test -p store --features kernel/gray-gateway`; the official build runs it too.
use kernel::{DEFAULT_GATEWAY_URL, GATEWAY_IS_GRAY};
use rusqlite::Connection;
use store::{SecretBackendMode, SqliteStore};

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
        "gatewayBaseUrl": DEFAULT_GATEWAY_URL, "globalUserRules": "", "balanceUsd": 0.0,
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

#[test]
fn gray_build_never_uses_the_shared_keychain_entry_for_its_gateway_key() {
    // `TestBlockedOsKeychain` is the keychain mode with a provider that panics (STO-016) the moment
    // it is reached, so this exercises the real keychain routing without touching the user's keychain.
    let dir = tempfile::tempdir().expect("temporary data directory");
    let db = dir.path().join("state.sqlite3");
    let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::TestBlockedOsKeychain)
            .expect("open");
        let cfg = app.get_config().expect("config");
        app.save_config(&kernel::GlobalConfig {
            api_key: "sk-gray-only".into(),
            ..cfg
        })
        .expect("save key")
    }));
    if GATEWAY_IS_GRAY {
        // The single keychain entry holds the official gateway's key until per-gateway slots
        // exist, so the gray key stays in this build's own data directory and Settings says so.
        let saved = attempt.expect("gray build stores its key without reaching the keychain");
        assert!(saved.has_api_key);
        assert!(
            saved.keychain_degraded,
            "the file fallback is reported to the user"
        );
        let file =
            std::fs::read_to_string(dir.path().join(".noexp_secret")).expect("0600 key file");
        assert!(file.contains("sk-gray-only"));
    } else {
        assert!(
            attempt.is_err(),
            "the official build still routes its key to the keychain entry"
        );
    }
}
