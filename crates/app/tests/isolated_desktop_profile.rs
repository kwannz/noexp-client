use app::{DesktopProfile, SecretBackendMode};
use std::fs;
use store::instance_lock::{DEFAULT_APP_IDENTIFIER, LEGACY_APP_IDENTIFIER, LEGACY_DB_FILE_NAME};
use store::SqliteStore;

#[test]
fn explicit_profile_preserves_the_old_sqlite_and_system_launch_migrates_it() {
    let scratch = tempfile::tempdir().expect("temporary native profiles");
    for (case, explicit) in [("normal", false), ("explicit", true)] {
        let parent = scratch.path().join(case);
        let old = parent.join(LEGACY_APP_IDENTIFIER);
        fs::create_dir_all(&old).unwrap();
        let legacy_db = old.join(LEGACY_DB_FILE_NAME);
        let original = {
            let store =
                SqliteStore::open_with_secret_mode(&legacy_db, SecretBackendMode::File).unwrap();
            store
                .create_conversation(Some("migration marker".into()), None, None)
                .unwrap()
                .id
        };
        let root = parent.join(DEFAULT_APP_IDENTIFIER);
        let profile =
            DesktopProfile::resolve(explicit.then(|| root.clone().into_os_string()), || {
                assert!(
                    !explicit,
                    "an override must not resolve a system app directory"
                );
                Ok(root.clone())
            })
            .unwrap();
        let (_lock, ctx) = profile.open(|| Ok(SecretBackendMode::File)).unwrap();
        let found = ctx
            .list_conversations(None)
            .unwrap()
            .iter()
            .any(|item| item.id == original);
        assert_eq!(found, !explicit, "{case}");
        let source =
            SqliteStore::open_with_secret_mode(&legacy_db, SecretBackendMode::File).unwrap();
        assert!(source
            .list_conversations(None)
            .unwrap()
            .iter()
            .any(|item| item.id == original));
    }
}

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
