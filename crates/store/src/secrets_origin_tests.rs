//! 职责：验证多源 `.noexp_secret` 按规范化 origin 分槽、并发写入/删除合并与 0600 权限不变量。
//! 边界与依赖：仅在 `#[cfg(test)]` 下编译，使用真实 `SecretStore`、临时目录与多线程；不读写系统凭据。
//! 核心不变量：并发写不同 origin 绝不互相覆盖；删除只产生本槽 tombstone；文件与锁始终 0600。

use super::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn file_store(dir: &Path) -> SecretStore {
    SecretStore::for_db_path_with_mode(&dir.join("app.db"), SecretBackendMode::File).unwrap()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn origins_are_canonicalized_and_each_origin_has_an_isolated_slot() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());

    store
        .set_api_key_for_origin("HTTPS://API.Example.com.:443/v1/", "key-default-port")
        .unwrap();
    store
        .set_api_key_for_origin("https://api.example.com:8443/v1", "key-alt-port")
        .unwrap();
    store
        .set_api_key_for_origin("https://other.example.com", "key-other-host")
        .unwrap();

    assert_eq!(
        normalize_origin("HTTPS://API.Example.com.:443/v1/").unwrap(),
        "https://api.example.com"
    );
    assert_eq!(
        store
            .get_api_key_for_origin("https://API.example.com/other/path")
            .unwrap()
            .as_deref(),
        Some("key-default-port")
    );
    assert_eq!(
        store
            .get_api_key_for_origin("https://api.example.com:8443")
            .unwrap()
            .as_deref(),
        Some("key-alt-port")
    );
    assert_eq!(
        store
            .get_api_key_for_origin("https://other.example.com/v1")
            .unwrap()
            .as_deref(),
        Some("key-other-host")
    );

    // Same origin, different path: one slot, updated in place.
    store
        .set_api_key_for_origin("https://api.example.com/v2", "key-replaced")
        .unwrap();
    assert_eq!(
        store
            .get_api_key_for_origin("https://api.example.com")
            .unwrap()
            .as_deref(),
        Some("key-replaced")
    );

    // Deleting one origin leaves the other port and host untouched.
    store
        .delete_api_key_for_origin("https://api.example.com")
        .unwrap();
    assert!(store
        .get_api_key_for_origin("https://api.example.com")
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .get_api_key_for_origin("https://api.example.com:8443")
            .unwrap()
            .as_deref(),
        Some("key-alt-port")
    );
    assert_eq!(
        store
            .get_api_key_for_origin("https://other.example.com")
            .unwrap()
            .as_deref(),
        Some("key-other-host")
    );

    let raw: Value =
        serde_json::from_str(&fs::read_to_string(store.secret_path()).unwrap()).unwrap();
    assert_eq!(raw["v"], 1);
    assert!(raw["gateways"]["https://api.example.com"].is_object());
    assert!(raw["gateways"]["https://api.example.com:8443"].is_object());
    assert!(raw["gateways"]["https://other.example.com"].is_object());
    assert!(!raw["gateways"]
        .as_object()
        .unwrap()
        .keys()
        .any(|key| key.contains("/v1") || key.contains("/other/path")));

    #[cfg(unix)]
    {
        assert_eq!(mode(store.secret_path()), 0o600);
        assert_eq!(mode(&store.sibling_path(".lock")), 0o600);
    }
}

#[test]
fn invalid_or_non_https_origins_are_rejected_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    for origin in [
        "http://api.example.com",
        "https://127.0.0.1",
        "https://localhost",
        "https://api.example.com/v1#fragment",
    ] {
        assert!(
            store
                .set_api_key_for_origin(origin, "must-not-save")
                .is_err(),
            "{origin}"
        );
        assert!(store.get_api_key_for_origin(origin).is_err(), "{origin}");
    }
    assert!(!store.secret_path().exists());
}

#[test]
fn origin_methods_refuse_a_raw_palace_secret_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("palace.secret");
    let store = SecretStore::for_file_backend(path.clone());
    for error in [
        store
            .get_api_key_for_origin("https://api.example.com")
            .unwrap_err(),
        store
            .set_api_key_for_origin("https://api.example.com", "key")
            .unwrap_err(),
        store
            .delete_api_key_for_origin("https://api.example.com")
            .unwrap_err(),
    ] {
        assert_eq!(error.code(), "STO-029");
    }
    assert!(!path.exists());
}

fn origin_strategy() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9]{1,12}".prop_map(|name| format!("https://{name}.example.com"))
}

fn operations_strategy() -> impl Strategy<Value = Vec<(bool, String)>> {
    prop::collection::vec(
        (any::<bool>(), "[A-Za-z0-9_-]{3,20}".prop_map(String::from)),
        1..5,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_concurrent_origin_writes_and_deletes_merge_without_losing_slots(
        per_origin in prop::collection::btree_map(origin_strategy(), operations_strategy(), 1..6),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("app.db");
        let expected: BTreeMap<String, Option<String>> = per_origin
            .iter()
            .map(|(origin, operations)| {
                let last = operations.last().expect("at least one operation");
                (origin.clone(), last.0.then(|| last.1.clone()))
            })
            .collect();

        std::thread::scope(|scope| {
            for (origin, operations) in &per_origin {
                let db_path = db_path.clone();
                scope.spawn(move || {
                    let store = SecretStore::for_db_path_with_mode(
                        &db_path,
                        SecretBackendMode::File,
                    )
                    .unwrap();
                    for (set, key) in operations {
                        if *set {
                            store.set_api_key_for_origin(origin, key).unwrap();
                        } else {
                            store.delete_api_key_for_origin(origin).unwrap();
                        }
                    }
                });
            }
        });

        let reopened = SecretStore::for_db_path_with_mode(
            &db_path,
            SecretBackendMode::File,
        )
        .unwrap();
        for (origin, key) in &expected {
            let actual = reopened.get_api_key_for_origin(origin).unwrap();
            prop_assert_eq!(
                actual.as_deref(),
                key.as_deref(),
                "origin {} lost its final value",
                origin
            );
        }

        let raw: Value =
            serde_json::from_str(&fs::read_to_string(reopened.secret_path()).unwrap()).unwrap();
        prop_assert_eq!(raw["v"].as_u64(), Some(1));
        let gateways = raw["gateways"].as_object().unwrap();
        let touched: BTreeSet<&str> = per_origin
            .iter()
            .filter(|(_, operations)| operations.iter().any(|(set, _)| *set))
            .map(|(origin, _)| origin.as_str())
            .collect();
        prop_assert_eq!(gateways.len(), touched.len());
        for origin in &touched {
            prop_assert!(gateways.get(*origin).is_some(), "missing slot {}", origin);
            prop_assert!(gateways[*origin]["generation"].as_u64().unwrap() > 0);
        }
        prop_assert!(!reopened.sibling_path(".tmp").exists());

        #[cfg(unix)]
        {
            prop_assert_eq!(mode(reopened.secret_path()), 0o600);
            prop_assert_eq!(mode(&reopened.sibling_path(".lock")), 0o600);
        }
    }
}

#[test]
fn pure_external_provider_repeated_saves_never_deadlock_and_purge_orphan_slots() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::SqliteStore::open_with_secret_mode(
        &dir.path().join("app.db"),
        SecretBackendMode::File,
    )
    .unwrap();
    let empty_conv = store
        .create_conversation(Some("Empty startup".into()), None, None)
        .unwrap();

    let mut cfg = store.get_config().unwrap();
    cfg.providers = vec![kernel::ModelProviderConfig {
        id: "deepseek".into(),
        name: "DeepSeek".into(),
        base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
        api_kind: kernel::ProviderApiKind::OpenAiCompletions,
        enabled: true,
        api_key: "DUMMY_DEEPSEEK_SECRET".into(),
        has_api_key: false,
    }];
    let saved1 = store.save_config(&cfg).unwrap();
    let ds_spec = kernel::ModelSpec {
        id: "deepseek/deepseek-chat".into(),
        name: "DeepSeek Chat".into(),
        provider: "DeepSeek".into(),
        provider_id: "deepseek".into(),
        context_window: Some(128_000),
        kind: kernel::ModelKind::Chat,
        is_estimated: false,
        supported_efforts: Vec::new(),
        default_effort: None,
        unsupported_efforts: Vec::new(),
    };
    store
        .save_provider_catalog_cache("deepseek", &[ds_spec])
        .unwrap();
    store
        .adopt_provider_default_model("deepseek/deepseek-chat")
        .unwrap();

    // Empty startup conversation adopts the provider default model.
    let convs = store.list_conversations(None).unwrap();
    let updated_conv = convs.iter().find(|c| c.id == empty_conv.id).unwrap();
    assert_eq!(updated_conv.active_model, "deepseek/deepseek-chat");

    // Repeated saves (even with stale factory default in client draft) never hit MDL-002.
    let saved2 = store.save_config(&saved1).unwrap();
    assert_eq!(saved2.default_model, "deepseek/deepseek-chat");
    assert_eq!(
        saved2.auxiliary_model.as_deref(),
        Some("deepseek/deepseek-chat")
    );
    assert_eq!(
        saved2.commit_model.as_deref(),
        Some("deepseek/deepseek-chat")
    );
    let saved3 = store.save_config(&saved2).unwrap();
    assert_eq!(saved3.default_model, "deepseek/deepseek-chat");

    // Changing base_url purges the old origin secret slot and invalidates stale catalog cache.
    let mut moved = saved3;
    moved.providers[0].base_url = "https://alt.deepseek.example/v1".into();
    moved.providers[0].api_key = "DUMMY_ALT_SECRET".into();
    let saved4 = store.save_config(&moved).unwrap();
    assert!(store
        .get_api_key_for_origin(kernel::DEFAULT_DEEPSEEK_BASE_URL)
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .get_api_key_for_origin("https://alt.deepseek.example/v1")
            .unwrap()
            .as_deref(),
        Some("DUMMY_ALT_SECRET")
    );
    assert!(store
        .load_provider_catalog_cache("deepseek")
        .unwrap()
        .is_empty());

    // Deleting the provider purges its remaining origin secret slot.
    let mut cleared = saved4;
    cleared.providers.clear();
    cleared.default_model = kernel::DEFAULT_MODEL_ID.into();
    cleared.auxiliary_model = None;
    cleared.commit_model = None;
    store.save_config(&cleared).unwrap();
    assert!(store
        .get_api_key_for_origin("https://alt.deepseek.example/v1")
        .unwrap()
        .is_none());
}
