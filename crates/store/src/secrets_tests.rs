//! 职责：使用真实文件验证凭据槽、原子替换、权限、错误缓存与宫殿原始文件。
//! 边界与依赖：仅测试本模块和临时目录，不使用系统凭据或替身后端。
//! 核心不变量：未知文档不覆写，撤销不复活，溢出及 I/O 失败不产生部分更新。
use super::*;
use kernel::OFFICIAL_GATEWAY_ORIGIN;
use serde_json::json;

fn other_origin() -> &'static str {
    if GATEWAY_ORIGIN == OFFICIAL_GATEWAY_ORIGIN {
        "https://pro.noexp.net"
    } else {
        OFFICIAL_GATEWAY_ORIGIN
    }
}

fn file_store(dir: &Path) -> SecretStore {
    SecretStore::for_db_path_with_mode(&dir.join("app.db"), SecretBackendMode::File).unwrap()
}

fn seed(store: &SecretStore, value: Value) {
    fs::write(store.secret_path(), value.to_string()).unwrap();
}

fn sign_in(token: &str) -> GatewaySignIn {
    GatewaySignIn {
        client_id: "local-client".into(),
        refresh_token: Secret::new(token),
    }
}

#[test]
fn this_build_uses_only_its_own_slot_of_the_local_secret_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    seed(
        &store,
        json!({"v":1,"future":"retained","gateways":{
            GATEWAY_ORIGIN:{"api_key":"own","generation":4,"updated_at_ms":10,"futureSlot":true},
            other_origin():{"api_key":"other","generation":8,"updated_at_ms":20}
        }}),
    );
    assert_eq!(store.get_api_key().unwrap().as_deref(), Some("own"));
    store.set_api_key("changed").unwrap();
    let record = store.slot_record(GATEWAY_ORIGIN).unwrap().unwrap();
    assert_eq!(record.generation, 5);
    assert!(record.updated_at_ms > 10);
    let doc: Value =
        serde_json::from_str(&fs::read_to_string(store.secret_path()).unwrap()).unwrap();
    assert_eq!(doc["gateways"][other_origin()]["api_key"], "other");
    assert_eq!(doc["gateways"][other_origin()]["generation"], 8);
    assert_eq!(doc["future"], "retained");
    assert_eq!(doc["gateways"][GATEWAY_ORIGIN]["futureSlot"], true);
}

#[test]
fn a_pre_slot_file_is_rewritten_for_this_build_without_changing_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    fs::write(store.secret_path(), " legacy-local-key \n").unwrap();
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("legacy-local-key")
    );
    let raw = fs::read_to_string(store.secret_path()).unwrap();
    let doc: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        doc["gateways"][GATEWAY_ORIGIN]["api_key"],
        "legacy-local-key"
    );
    assert!(doc["gateways"][other_origin()].is_null());
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("legacy-local-key")
    );
    assert_eq!(fs::read_to_string(store.secret_path()).unwrap(), raw);
}

#[test]
fn a_newer_or_unreadable_document_is_never_overwritten_and_can_be_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    for raw in ["{invalid", "{\"v\":2,\"gateways\":{}}"] {
        fs::write(store.secret_path(), raw).unwrap();
        assert!(store.get_api_key().is_err());
        assert!(store.set_api_key("replacement").is_err());
        assert!(store.delete_api_key().is_err());
        assert_eq!(fs::read_to_string(store.secret_path()).unwrap(), raw);
        assert!(store.get_cached_api_key().is_none());
        fs::write(store.secret_path(), Doc::empty().encode()).unwrap();
        store.set_api_key("repaired").unwrap();
        assert_eq!(store.get_api_key().unwrap().as_deref(), Some("repaired"));
    }
}

#[test]
fn a_stale_store_never_restores_a_deleted_credential_or_a_removed_file() {
    let dir = tempfile::tempdir().unwrap();
    let first = file_store(dir.path());
    let second = file_store(dir.path());
    first.set_api_key("old").unwrap();
    first.set_sign_in(&sign_in("refresh-old")).unwrap();
    second.get_api_key().unwrap();
    first.delete_api_key().unwrap();
    first.clear_account(true).unwrap();
    let deleted = first.slot_record(GATEWAY_ORIGIN).unwrap().unwrap();
    second.ensure_device_id().unwrap();
    assert!(second.get_api_key().unwrap().is_none());
    assert!(second.get_sign_in().unwrap().is_none());
    assert!(
        second
            .slot_record(GATEWAY_ORIGIN)
            .unwrap()
            .unwrap()
            .generation
            > deleted.generation
    );
    second.set_api_key("cached").unwrap();
    fs::remove_file(second.secret_path()).unwrap();
    second.set_sign_in(&sign_in("fresh-refresh")).unwrap();
    assert!(second.get_api_key().unwrap().is_none());
}

#[test]
fn local_reads_create_a_private_document_and_repair_broad_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    assert_eq!(store.last_op(), SecretLastOp::NotYetAccessed);
    assert!(store.get_api_key().unwrap().is_none());
    assert!(store.secret_path().is_file());
    #[cfg(unix)]
    {
        fs::set_permissions(store.secret_path(), fs::Permissions::from_mode(0o644)).unwrap();
        store.get_api_key().unwrap();
        assert_eq!(
            fs::metadata(store.secret_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(store.sibling_path(".lock"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    assert!(
        matches!(store.last_op(), SecretLastOp::Succeeded { backend, .. } if backend == "file_0600")
    );
}

#[test]
fn abandoned_temporary_files_are_discarded_without_replaying_their_contents() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    store.set_api_key("committed").unwrap();
    fs::write(store.sibling_path(".tmp"), "uncommitted").unwrap();
    assert_eq!(store.get_api_key().unwrap().as_deref(), Some("committed"));
    assert!(!store.sibling_path(".tmp").exists());
    fs::write(store.sibling_path(".tmp"), "uncommitted").unwrap();
    store.delete_api_key().unwrap();
    assert!(!store.sibling_path(".tmp").exists());
    assert!(file_store(dir.path()).get_api_key().unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn secret_and_lock_symlinks_are_refused_without_touching_their_targets() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    let victim = dir.path().join("victim");
    fs::write(&victim, "untouched").unwrap();
    symlink(&victim, store.secret_path()).unwrap();
    assert!(store.get_api_key().is_err());
    assert!(store.set_api_key("must-not-write").is_err());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
    fs::remove_file(store.secret_path()).unwrap();
    fs::remove_file(store.sibling_path(".lock")).unwrap();
    symlink(&victim, store.sibling_path(".lock")).unwrap();
    assert!(store.set_api_key("must-not-write").is_err());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
}

#[test]
fn failed_atomic_replacement_preserves_the_previous_document_and_clears_cache() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    store.set_api_key("committed").unwrap();
    let bytes = fs::read(store.secret_path()).unwrap();
    fs::create_dir(store.sibling_path(".tmp")).unwrap();
    assert!(store.set_api_key("uncommitted").is_err());
    assert_eq!(fs::read(store.secret_path()).unwrap(), bytes);
    assert!(store.get_cached_api_key().is_none());
    fs::remove_dir(store.sibling_path(".tmp")).unwrap();
    assert_eq!(store.get_api_key().unwrap().as_deref(), Some("committed"));
}

#[test]
fn exhausted_slot_metadata_is_rejected_without_partial_updates_or_global_poisoning() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    for (generation, timestamp) in [(u64::MAX, 1), (1, i64::MAX)] {
        seed(
            &store,
            json!({"v":1,"gateways":{GATEWAY_ORIGIN:{"api_key":"kept","generation":generation,"updated_at_ms":timestamp}}}),
        );
        let bytes = fs::read(store.secret_path()).unwrap();
        assert_eq!(store.get_api_key().unwrap().as_deref(), Some("kept"));
        let error = store.set_api_key("rejected").unwrap_err();
        assert_eq!(error.code(), "STO-028");
        assert_eq!(error.class(), ErrorClass::UserFixable);
        assert_eq!(fs::read(store.secret_path()).unwrap(), bytes);
        assert!(store.get_cached_api_key().is_none());
        let other = tempfile::tempdir().unwrap();
        file_store(other.path()).set_api_key("independent").unwrap();
    }
    seed(
        &store,
        json!({"v":1,"gateways":{other_origin():{"api_key":"other","generation":u64::MAX,"updated_at_ms":i64::MAX}}}),
    );
    store.set_api_key("own-normal").unwrap();
    assert_eq!(store.get_api_key().unwrap().as_deref(), Some("own-normal"));
    assert_eq!(
        store
            .slot_record(other_origin())
            .unwrap()
            .unwrap()
            .generation,
        u64::MAX
    );
}

#[test]
fn the_sign_in_is_saved_in_this_builds_slot_next_to_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    store.set_api_key("manual").unwrap();
    let device = store.ensure_device_id().unwrap();
    store.set_sign_in(&sign_in("refresh")).unwrap();
    store.clear_account(true).unwrap();
    assert!(store.get_sign_in().unwrap().is_none());
    assert_eq!(store.get_api_key().unwrap().as_deref(), Some("manual"));
    store.set_app_key(&Secret::new("app-key")).unwrap();
    store.set_sign_in(&sign_in("refresh-new")).unwrap();
    store.clear_account(true).unwrap();
    let reopened = file_store(dir.path());
    assert!(reopened.get_sign_in().unwrap().is_none());
    assert!(reopened.get_api_key().unwrap().is_none());
    assert_eq!(reopened.ensure_device_id().unwrap(), device);
}

#[test]
fn a_slot_with_an_unreadable_sign_in_is_left_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let store = file_store(dir.path());
    seed(
        &store,
        json!({"v":1,"gateways":{GATEWAY_ORIGIN:{"oauth":{"client_id":"client","refresh_token":42}}}}),
    );
    let bytes = fs::read(store.secret_path()).unwrap();
    assert!(store.get_sign_in().is_err());
    assert!(store.set_sign_in(&sign_in("rejected")).is_err());
    assert_eq!(fs::read(store.secret_path()).unwrap(), bytes);
}

#[test]
fn memory_stores_are_independent_and_do_not_create_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let first = SecretStore::for_db_path_with_mode(
        &dir.path().join("memory.db"),
        SecretBackendMode::Memory,
    )
    .unwrap();
    let second = SecretStore::in_memory();
    first.set_api_key("memory-only").unwrap();
    assert!(second.get_api_key().unwrap().is_none());
    assert_eq!(first.get_api_key().unwrap().as_deref(), Some("memory-only"));
    first.delete_api_key().unwrap();
    assert!(first.get_api_key().unwrap().is_none());
    assert!(
        matches!(first.last_op(), SecretLastOp::Succeeded { backend, .. } if backend == "memory")
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
