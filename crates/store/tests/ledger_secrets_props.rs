//! 职责：验证唯一 0600 文件中的正式/灰度槽隔离、代际与 HLC 单调性及 OAuth 消费墓碑。
//! 边界与依赖：真实 SecretStore、多实例与临时文件；属性生成器只产生用户操作，不替换持久化实现。
//! 核心不变量：每次读取以锁内磁盘为准，其他槽不丢失，已消费令牌不被旧实例复活，临时文件不能冒充提交。

use kernel::{Secret, GATEWAY_ORIGIN};
use proptest::prelude::*;
use serde_json::json;
use std::fs;
use store::{GatewaySignIn, SecretBackendMode, SecretStore};
use tempfile::tempdir;

#[path = "support/secret_files.rs"]
mod secret_files;

fn peer_origin() -> &'static str {
    if kernel::GATEWAY_IS_GRAY {
        kernel::OFFICIAL_GATEWAY_ORIGIN
    } else {
        "https://pro.noexp.net"
    }
}

fn sign_in(token: &str) -> GatewaySignIn {
    GatewaySignIn {
        client_id: "file-property".into(),
        refresh_token: Secret::new(token),
    }
}

#[derive(Debug, Clone)]
enum SecretOp {
    SetManualKey(u8),
    SetAppKey(u8),
    DeleteKey,
    SetSignIn(u8),
    OAuthConsume(u8),
    ClearAccount(bool),
    Read,
    ReopenWithStaleTmp,
    OtherInstanceWrite(u8),
}

fn operations() -> impl Strategy<Value = SecretOp> {
    prop_oneof![
        any::<u8>().prop_map(SecretOp::SetManualKey),
        any::<u8>().prop_map(SecretOp::SetAppKey),
        Just(SecretOp::DeleteKey),
        any::<u8>().prop_map(SecretOp::SetSignIn),
        (0_u8..3).prop_map(SecretOp::OAuthConsume),
        any::<bool>().prop_map(SecretOp::ClearAccount),
        Just(SecretOp::Read),
        Just(SecretOp::ReopenWithStaleTmp),
        any::<u8>().prop_map(SecretOp::OtherInstanceWrite),
    ]
}

proptest! {
    #[test]
    fn prop_slot_isolation_atomic_0600_and_monotonic_oauth_merge(
        ops in prop::collection::vec(operations(), 8..=26),
    ) {
        let dir = tempdir().unwrap();
        let db = dir.path().join("state.db");
        let path = dir.path().join(".noexp_secret");
        let tmp = dir.path().join(".noexp_secret.tmp");
        let peer = json!({"api_key": "peer-key", "generation": 9, "updated_at_ms": 17});
        secret_files::write_document(&path, &json!({"v": 1, "gateways": {peer_origin(): peer.clone()}}));
        let open = || SecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();
        let mut first = open();
        let second = open();
        let mut key: Option<String> = None;
        let mut source: Option<&str> = None;
        let mut token: Option<String> = None;
        let mut consumed = Vec::new();
        let mut generation = 0;
        let mut timestamp = 0;

        for (step, operation) in ops.into_iter().enumerate() {
            match operation {
                SecretOp::SetManualKey(n) => {
                    let value = format!("manual-{n}-{step}");
                    first.set_api_key(&value).unwrap();
                    key = Some(value);
                    source = Some("manual");
                }
                SecretOp::SetAppKey(n) => {
                    let value = format!("app-{n}-{step}");
                    first.set_app_key(&Secret::new(&value)).unwrap();
                    key = Some(value);
                    source = Some("app");
                }
                SecretOp::DeleteKey => {
                    first.delete_api_key().unwrap();
                    key = None;
                    source = None;
                }
                SecretOp::SetSignIn(n) => {
                    if let Some(old) = token.take() { consumed.push(old); }
                    let value = format!("rt-prop-{n}-{step}");
                    first.set_sign_in(&sign_in(&value)).unwrap();
                    token = Some(value);
                }
                SecretOp::OAuthConsume(outcome) => {
                    if let Some(old) = token.take() {
                        first.clear_account(false).unwrap();
                        match outcome {
                            0 => {
                                // A request proven not to have left the machine may restore its token.
                                first.set_sign_in(&sign_in(&old)).unwrap();
                                token = Some(old);
                            }
                            1 => { consumed.push(old); first = open(); }
                            _ => {
                                consumed.push(old);
                                let value = format!("rt-prop-renewed-{step}");
                                first.set_sign_in(&sign_in(&value)).unwrap();
                                token = Some(value);
                            }
                        }
                    }
                }
                SecretOp::ClearAccount(clear_app) => {
                    if let Some(old) = token.take() { consumed.push(old); }
                    first.clear_account(clear_app).unwrap();
                    if clear_app && source == Some("app") { key = None; source = None; }
                }
                SecretOp::Read => { first.get_sign_in().unwrap(); }
                SecretOp::ReopenWithStaleTmp => {
                    // Uncommitted bytes are a real filesystem fixture, never a replacement backend.
                    fs::write(&tmp, "uncommitted old refresh token").unwrap();
                    first = open();
                }
                SecretOp::OtherInstanceWrite(n) => {
                    let value = format!("second-{n}-{step}");
                    second.set_api_key(&value).unwrap();
                    key = Some(value);
                    source = Some("manual");
                }
            }
            for store in [&first, &second] {
                prop_assert_eq!(store.get_api_key().unwrap(), key.clone());
                let actual_source = store.key_source().unwrap();
                prop_assert_eq!(actual_source.as_deref(), source);
                let actual = store.get_sign_in().unwrap().map(|value| value.refresh_token.expose().to_owned());
                prop_assert_eq!(actual.clone(), token.clone());
                if let Some(value) = actual { prop_assert!(!consumed.contains(&value)); }
            }
            if let Some(record) = first.slot_record(GATEWAY_ORIGIN).unwrap() {
                prop_assert!(record.generation >= generation);
                prop_assert!(record.updated_at_ms >= timestamp);
                generation = record.generation;
                timestamp = record.updated_at_ms;
            }
            let document = secret_files::read_document(&path);
            prop_assert_eq!(&document["gateways"][peer_origin()], &peer);
            #[cfg(unix)] {
                use std::os::unix::fs::PermissionsExt;
                prop_assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            }
            let debug = format!("{:?}", first.get_sign_in());
            prop_assert!(!debug.contains("rt-prop-"), "Debug leaked refresh token");
        }
        let restarted = open();
        prop_assert_eq!(restarted.get_api_key().unwrap(), key);
        prop_assert_eq!(restarted.get_sign_in().unwrap().map(|value| value.refresh_token.expose().to_owned()), token);
    }
}

#[cfg(unix)]
#[test]
fn secret_file_never_reads_or_writes_through_symlink_target() {
    let dir = tempdir().unwrap();
    let victim = dir.path().join("victim.json");
    secret_files::write_document(
        &victim,
        &json!({"v": 1, "gateways": {GATEWAY_ORIGIN: {"api_key": "victim-key"}}}),
    );
    let before = fs::read(&victim).unwrap();
    let path = dir.path().join(".noexp_secret");
    std::os::unix::fs::symlink(&victim, &path).unwrap();
    let store = SecretStore::for_db_path_with_mode(&dir.path().join("db"), SecretBackendMode::File)
        .unwrap();
    assert!(
        store.get_api_key().is_err(),
        "a linked file is not an owned credential document"
    );
    assert!(store.set_api_key("replacement-key").is_err());
    assert_eq!(fs::read(&victim).unwrap(), before);
    fs::remove_file(&path).unwrap();
    store.set_api_key("replacement-key").unwrap();
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("replacement-key")
    );
}
