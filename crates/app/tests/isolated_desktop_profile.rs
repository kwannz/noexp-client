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
    let (_lock, ctx) = profile
        .open(|| {
            Err(kernel::AppError::InvalidInput(
                "system backend requested".into(),
            ))
        })
        .expect("isolated startup needs no system backend");
    let marker = uuid::Uuid::new_v4().to_string();
    let mut config = ctx.get_config().unwrap();
    config.api_key = marker.clone();
    ctx.store.save_config(&config).unwrap();
    assert!(root
        .join(store::secrets::FALLBACK_SECRET_FILE_NAME)
        .is_file());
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
