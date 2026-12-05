//! 职责：`crates/app` 集成测试用例模块 `isolated_desktop_profile`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

use app::{DesktopProfile, SecretBackendMode};
use store::SqliteStore;

#[test]
fn explicit_profile_stores_credentials_in_its_own_directory() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("explicit");
    let profile = DesktopProfile::resolve(Some(root.clone().into_os_string()), || {
        panic!("system directory requested")
    })
    .unwrap();
    let (_lock, ctx) = profile.open(|| Ok(SecretBackendMode::File)).unwrap();
    let marker = uuid::Uuid::new_v4().to_string();
    let mut config = ctx.get_config().unwrap();
    config.api_key = marker.clone();
    ctx.store.save_config(&config).unwrap();
    assert!(root.join(store::secrets::SECRET_FILE_NAME).is_file());
    drop(ctx);
    let reopened = SqliteStore::open_with_secret_mode(
        root.join(store::DEFAULT_DB_FILE_NAME),
        SecretBackendMode::File,
    )
    .unwrap();
    assert_eq!(reopened.get_config().unwrap().api_key, marker);
}

#[test]
fn relative_override_fails_before_selecting_a_system_profile() {
    let result = DesktopProfile::resolve(Some("relative-dir".into()), || {
        panic!("unexpected system selection")
    });
    assert!(result.is_err());
}

#[test]
fn explicit_profile_rejects_invalid_secret_configuration_before_creating_data() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("invalid");
    let profile = DesktopProfile::resolve(Some(root.clone().into_os_string()), || {
        panic!("system directory requested")
    })
    .unwrap();
    let error = profile
        .open(|| {
            Err(kernel::AppError::coded(
                "CFG-001",
                kernel::ErrorClass::UserFixable,
                "Unsupported secret backend: keychain",
            ))
        })
        .err()
        .unwrap();
    assert_eq!(error.code(), "CFG-001");
    assert!(!root.exists());
}
