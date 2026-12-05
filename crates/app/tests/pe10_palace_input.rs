//! 职责：PE10-PALACE-INPUT-01 验证宫殿 ID 在持久化前统一校验。
//! 边界与依赖：真实 AppContext、SQLite 和凭据文件；仅使用临时数据目录。
//! 核心不变量：无效 ID 无论是否携带外部密钥都不能留下数据库或文件记录。
use app::{AppContext, SecretBackendMode};
use kernel::{MemoryBackendKind, PalaceConfig};

#[test]
fn invalid_palace_id_never_leaves_persisted_state() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = AppContext::open_with_secret_mode(dir.path().join("app.db"), SecretBackendMode::File)
        .unwrap();
    for id in ["PALACE_A", "palace/a", " palace_a ", " "] {
        for key in [None, Some("fixture-only-value".into())] {
            let palace = PalaceConfig {
                id: id.into(),
                name: "Input validation".into(),
                backend: MemoryBackendKind::EmbeddedSqlite,
                external_url: None,
                external_api_key: key,
                has_external_api_key: false,
                chunk_size: 800,
                chunk_overlap: 0,
                updated_at: String::new(),
            };
            assert!(ctx.save_palace(&palace).is_err(), "must reject {id:?}");
            assert!(
                ctx.list_palaces().unwrap().is_empty(),
                "failed save left a palace"
            );
            assert!(!std::fs::read_dir(dir.path()).unwrap().any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".noexp_palace_")));
        }
    }
}
