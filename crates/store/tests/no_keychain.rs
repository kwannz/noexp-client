//! 职责：通过真实入口配置、磁盘和并发实例验证唯一受限文件密钥后端。
//! 边界与依赖：使用 store 公共 API、临时目录与测试子进程，不调用系统凭据接口。
//! 核心不变量：默认选择文件，失败不保留可用缓存，并发修改不丢代际或凭据槽。
use std::process::Command;
use std::sync::{Arc, Barrier};

use store::{SecretBackendMode, SecretStore};

#[test]
fn entrypoint_defaults_to_file_without_test_overrides() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "local_secret_configuration_child", "--nocapture"])
        .env("NOEXP_SECRET_CONFIGURATION_CHILD", "default-file")
        .env_remove("NOEXP_SECRET_BACKEND")
        .env_remove("NOEXP_TEST_MODE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn local_secret_configuration_child() {
    if std::env::var("NOEXP_SECRET_CONFIGURATION_CHILD").as_deref() != Ok("default-file") {
        return;
    }
    assert_eq!(
        SecretBackendMode::from_entrypoint_env().unwrap(),
        SecretBackendMode::File
    );
}

#[test]
fn independent_file_writers_preserve_every_committed_generation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let count = 8;
    let writes = 16;
    let barrier = Arc::new(Barrier::new(count));
    let outcomes = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..count)
            .map(|writer| {
                let barrier = Arc::clone(&barrier);
                let path = &path;
                scope.spawn(move || {
                    let store =
                        SecretStore::for_db_path_with_mode(path, SecretBackendMode::File).unwrap();
                    barrier.wait();
                    for update in 0..writes {
                        store.set_api_key(&format!("local-test-{writer}-{update}"))?;
                    }
                    Ok::<_, kernel::AppError>(())
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(outcomes.iter().all(Result::is_ok), "{outcomes:?}");
    let store = SecretStore::for_db_path_with_mode(&path, SecretBackendMode::File).unwrap();
    assert_eq!(
        store
            .slot_record(kernel::GATEWAY_ORIGIN)
            .unwrap()
            .unwrap()
            .generation,
        u64::try_from(count * writes).unwrap()
    );
}

#[test]
fn a_failed_file_read_clears_the_usable_cached_credential() {
    let dir = tempfile::tempdir().unwrap();
    let store =
        SecretStore::for_db_path_with_mode(&dir.path().join("app.db"), SecretBackendMode::File)
            .unwrap();
    store.set_api_key("local-test-credential").unwrap();
    assert!(store.get_cached_api_key().is_some());
    std::fs::remove_file(store.secret_path()).unwrap();
    std::fs::create_dir(store.secret_path()).unwrap();
    assert!(store.get_api_key().is_err());
    assert!(
        store.get_cached_api_key().is_none(),
        "failed storage must not leave a usable old credential"
    );
}

#[test]
fn palace_files_stay_raw_and_are_removed_on_delete() {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".noexp_palace_local.secret");
    let raw = SecretStore::for_file_backend(path.clone());
    raw.set_api_key(" raw-palace-key ").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "raw-palace-key");
    assert_eq!(
        raw.get_api_key().unwrap().as_deref(),
        Some("raw-palace-key")
    );
    #[cfg(unix)]
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    raw.delete_api_key().unwrap();
    assert!(!path.exists());
    assert!(raw.get_api_key().unwrap().is_none());
}
