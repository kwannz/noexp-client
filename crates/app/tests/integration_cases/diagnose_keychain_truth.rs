//! 职责：`crates/app` 集成测试用例模块 `diagnose_keychain_truth`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Item 2.5.4e tests:
//! `diagnose` keychain item reports the last real keychain read/write outcome
//! (success or error code) without reading a stale config flag or performing
//! any extra OS keychain read during `diagnose`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app::diagnose::DiagnoseReport;
use app::Command;
use kernel::{HealthCheckStatus, RunEvent};
use store::{KeyringProvider, KeyringSecretStore, SqliteStore};
use tempfile::tempdir;

use crate::support;

#[derive(Default)]
struct CountingKeyringProvider {
    entries: Mutex<HashMap<(String, String), String>>,
    get_calls: AtomicUsize,
    set_calls: AtomicUsize,
    fail_writes: AtomicBool,
}

impl CountingKeyringProvider {
    fn stored(&self, service: &str, account: &str) -> Option<String> {
        let guard = self.entries.lock().expect("lock entries");
        guard
            .get(&(service.to_string(), account.to_string()))
            .cloned()
    }
}

impl KeyringProvider for CountingKeyringProvider {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        self.get_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.stored(service, account))
    }

    /// A save reads the entry right before replacing it; that is part of the save, not a
    /// keychain read made by `diagnose`, so it is not counted in `get_calls`.
    fn get_password_before_write(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<String>, String> {
        Ok(self.stored(service, account))
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        self.set_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err("Simulated OS keychain locked (errSecInteractionNotAllowed)".to_string());
        }
        let mut guard = self.entries.lock().expect("lock entries");
        guard.insert(
            (service.to_string(), account.to_string()),
            secret.to_string(),
        );
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        let mut guard = self.entries.lock().expect("lock entries");
        guard.remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

#[test]
fn diagnose_keychain_reports_last_real_op_without_extra_keychain_reads() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("diag-keychain.db");
        let provider = Arc::new(CountingKeyringProvider::default());
        let secret_store = Arc::new(KeyringSecretStore::with_provider(
            "ai.noexp.workspace",
            "gateway_api_key",
            dir.path().join(".noexp_secret"),
            Arc::clone(&provider) as Arc<dyn KeyringProvider>,
        ));
        let sqlite = SqliteStore::open_with_secret_backend(&db_path, secret_store)
            .expect("open sqlite with counting keyring");
        let store = Arc::new(sqlite);

        // The gateway probe must never reach the real NOEXP gateway: the shared fixture points the
        // real HTTP client at a closed loopback port and keeps the SSH probe isolated; only the
        // store carries the counting keyring.
        let closed_gateway = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .expect("reserve a closed loopback port");
        let ctx = support::open_with(
            dir.path(),
            closed_gateway,
            support::Ports {
                store: Some(store),
                ..support::Ports::default()
            },
        );
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});

        // 1. Fresh start: zero keychain reads performed so far.
        //    Running `diagnose` MUST NOT perform an extra OS keychain read!
        let report1: DiagnoseReport = serde_json::from_value(
            ctx.dispatch(Command::RunDiagnose, Arc::clone(&sink))
                .await
                .expect("diagnose #1"),
        )
        .expect("parse report1");
        assert_eq!(
            provider.get_calls.load(Ordering::SeqCst),
            0,
            "diagnose must NEVER trigger an extra OS keychain read"
        );
        let kc1 = report1
            .items
            .iter()
            .find(|i| i.subsystem == "keychain")
            .expect("keychain item present");
        assert_eq!(kc1.status, HealthCheckStatus::Ok);
        assert!(
            kc1.message.to_ascii_lowercase().contains("not yet"),
            "before any real keychain op, diagnose must report not yet accessed, got: {}",
            kc1.message
        );

        // 2. Real keychain write FAILS (falls back to 0600 file with STO-010).
        provider.fail_writes.store(true, Ordering::SeqCst);
        let mut cfg = ctx.store.get_config().expect("get config before write");
        let reads_after_get_config = provider.get_calls.load(Ordering::SeqCst);
        assert_eq!(
            reads_after_get_config, 1,
            "first real get_config reads keychain once"
        );
        cfg.api_key = "sk-keychain-fail-probe".to_string();
        ctx.store
            .save_config(&cfg)
            .expect("save config degrades cleanly");

        let report2: DiagnoseReport = serde_json::from_value(
            ctx.dispatch(Command::RunDiagnose, Arc::clone(&sink))
                .await
                .expect("diagnose #2"),
        )
        .expect("parse report2");
        assert_eq!(
            provider.get_calls.load(Ordering::SeqCst),
            reads_after_get_config,
            "diagnose #2 must NOT trigger any extra OS keychain read"
        );
        let kc2 = report2
            .items
            .iter()
            .find(|i| i.subsystem == "keychain")
            .expect("keychain item present");
        assert_ne!(kc2.status, HealthCheckStatus::Ok);
        assert_eq!(
            kc2.error_code.as_deref(),
            Some("STO-010"),
            "diagnose must surface real keychain failure error code STO-010, got: {:?}",
            kc2
        );
        assert!(
            kc2.message.to_ascii_lowercase().contains("write"),
            "diagnose must report that the last real keychain write failed, got: {}",
            kc2.message
        );

        // 3. Keychain recovers and a real write SUCCEEDS.
        provider.fail_writes.store(false, Ordering::SeqCst);
        cfg.api_key = "sk-keychain-recovered-probe".to_string();
        ctx.store.save_config(&cfg).expect("save config succeeds");

        let report3: DiagnoseReport = serde_json::from_value(
            ctx.dispatch(Command::RunDiagnose, Arc::clone(&sink))
                .await
                .expect("diagnose #3"),
        )
        .expect("parse report3");
        assert_eq!(
            provider.get_calls.load(Ordering::SeqCst),
            reads_after_get_config,
            "diagnose #3 must NOT trigger any extra OS keychain read"
        );
        let kc3 = report3
            .items
            .iter()
            .find(|i| i.subsystem == "keychain")
            .expect("keychain item present");
        assert_eq!(kc3.status, HealthCheckStatus::Ok);
        assert_eq!(kc3.error_code, None);
        assert!(
            kc3.message.to_ascii_lowercase().contains("write")
                && kc3.message.to_ascii_lowercase().contains("succeeded"),
            "diagnose must report that the last real keychain write succeeded, got: {}",
            kc3.message
        );
    });
}
