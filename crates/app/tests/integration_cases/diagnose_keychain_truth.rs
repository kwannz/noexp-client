//! 职责：验证凭据诊断保留最近一次真实文件操作及其失败原因。
//! 边界与依赖：真实 SQLite、临时凭据文件与闭合环回网关，不使用凭据 provider 替身。
//! 核心不变量：诊断元数据探针不重读文件；网关认证使用最新文件，错误不被伪装成成功。

use std::sync::Arc;

use app::diagnose::DiagnoseReport;
use app::{Command, SecretBackendMode};
use kernel::{HealthCheckItem, HealthCheckStatus, RunEvent};
use store::SqliteStore;
use tempfile::tempdir;

use crate::support;

async fn credential_item(ctx: &app::AppContext) -> HealthCheckItem {
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_event: RunEvent| {});
    let report: DiagnoseReport = serde_json::from_value(
        ctx.dispatch(Command::RunDiagnose, sink)
            .await
            .expect("run actual probes"),
    )
    .expect("diagnose report");
    report
        .items
        .into_iter()
        .find(|item| item.subsystem == "keychain")
        .expect("legacy wire ID remains available")
}

#[test]
fn diagnose_credentials_report_real_file_failures_without_probe_io() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempdir().expect("tempdir");
        let sqlite = SqliteStore::open_with_secret_mode(
            dir.path().join("diagnose.db"),
            SecretBackendMode::File,
        )
        .expect("real file credential backend");
        let closed_gateway = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .expect("closed loopback gateway");
        let ctx = support::open_with(
            dir.path(),
            closed_gateway,
            support::Ports {
                store: Some(Arc::new(sqlite)),
                ..support::Ports::default()
            },
        );
        let secret = dir.path().join(".noexp_secret");
        let preserved = dir.path().join("preserved.secret");
        let mut config = ctx.store.get_config().expect("read empty credentials");
        let first = credential_item(&ctx).await;
        assert_eq!(first.status, HealthCheckStatus::Ok);
        assert!(first.message.contains("file_0600"));
        assert!(first.message.contains("credential read succeeded"));
        assert!(secret.is_file(), "empty document must exist on disk");

        config.api_key = "sk-diagnose-file-test".into();
        ctx.store
            .save_config(&config)
            .expect("real credential write");
        std::fs::rename(&secret, &preserved).unwrap();
        std::fs::create_dir(&secret).unwrap();
        config.api_key = "sk-diagnose-refused-write".into();
        let failure = ctx
            .store
            .save_config(&config)
            .expect_err("directory is not a credential file");
        let failed_code = failure.code().to_owned();
        std::fs::remove_dir(&secret).unwrap();
        std::fs::rename(&preserved, &secret).unwrap();

        // The file is readable again. The metadata probe must still report the failed write;
        // the subsequent gateway probe independently reads the repaired file for authentication.
        let failed_write = credential_item(&ctx).await;
        assert_eq!(failed_write.status, HealthCheckStatus::Error);
        assert_eq!(
            failed_write.error_code.as_deref(),
            Some(failed_code.as_str())
        );
        assert!(failed_write.message.contains("credential write failed"));
        assert!(!failed_write.message.contains(&config.api_key));

        std::fs::rename(&secret, &preserved).unwrap();
        std::fs::write(&secret, "{invalid document}").unwrap();
        let failure = ctx
            .store
            .get_config()
            .expect_err("a real read must reject the invalid document");
        let failed_code = failure.code().to_owned();
        assert!(ctx
            .store
            .get_config_without_secret()
            .unwrap()
            .api_key
            .is_empty());
        std::fs::remove_file(&secret).unwrap();
        std::fs::rename(&preserved, &secret).unwrap();
        let failed_read = credential_item(&ctx).await;
        assert_eq!(failed_read.status, HealthCheckStatus::Error);
        assert_eq!(
            failed_read.error_code.as_deref(),
            Some(failed_code.as_str())
        );
        assert!(failed_read.message.contains("credential read failed"));

        config.api_key = "sk-diagnose-recovered-file".into();
        ctx.store
            .save_config(&config)
            .expect("real write after repair");
        let recovered = credential_item(&ctx).await;
        assert_eq!(recovered.status, HealthCheckStatus::Ok);
        assert_eq!(recovered.error_code, None);
        assert!(recovered
            .message
            .contains("credential read succeeded (file_0600)"));
        assert_eq!(ctx.store.get_config().unwrap().api_key, config.api_key);
        for (generation, timestamp) in [(u64::MAX, 1), (1, i64::MAX)] {
            let document = serde_json::json!({
                "v": 1,
                "gateways": {
                    kernel::GATEWAY_ORIGIN: {
                        "api_key": "sk-kept-at-version-limit",
                        "generation": generation,
                        "updated_at_ms": timestamp,
                    },
                },
            });
            std::fs::write(&secret, document.to_string()).unwrap();
            let before = std::fs::read(&secret).unwrap();
            let error = ctx
                .store
                .save_config(&config)
                .expect_err("exhausted metadata must not wrap");
            assert_eq!(error.code(), "STO-028");
            assert_eq!(std::fs::read(&secret).unwrap(), before);
            let exhausted = credential_item(&ctx).await;
            assert_eq!(exhausted.status, HealthCheckStatus::Error);
            assert_eq!(exhausted.error_code.as_deref(), Some("STO-028"));
        }
        ctx.shutdown().await.unwrap();
    });
}
