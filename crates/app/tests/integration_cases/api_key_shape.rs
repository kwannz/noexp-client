//! 职责：`crates/app` 集成测试用例模块 `api_key_shape`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! UX-KEY-1: a value that cannot be an API key is refused on save and nothing is stored.
use std::sync::Arc;

use app::Command;
use kernel::{GlobalConfig, RunEvent};

fn key() -> String {
    format!("sk-{}", "0123456789abcdef".repeat(4))
}

async fn save(ctx: &app::AppContext, api_key: String) -> kernel::AppResult<GlobalConfig> {
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_event: RunEvent| {});
    let config = GlobalConfig {
        api_key,
        ..ctx.get_config().expect("config")
    };
    ctx.dispatch(Command::SaveConfig { config }, sink)
        .await
        .map(|value| serde_json::from_value(value).expect("saved config"))
}

#[test]
fn a_pasted_paragraph_or_oversized_value_is_refused_and_nothing_is_saved() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("isolated application");
            let ctx = app::AppContext::open_with_secret_mode(
                dir.path().join("app.db"),
                app::SecretBackendMode::File,
            )
            .expect("application");

            // The value observed in the field: the key followed by several pasted lines (497 chars).
            let pasted = format!(
                "{}\n\nUse this key for the NOEXP gateway.\n{}",
                key(),
                "Pasted notes. ".repeat(30)
            );
            for (value, code) in [
                (pasted, "CFG-002"),
                (format!("{} {}", key(), key()), "CFG-002"),
                (format!("{}\t", key()) + "x", "CFG-002"),
                ("k".repeat(257), "CFG-003"),
            ] {
                let error = save(&ctx, value).await.expect_err("not a key");
                assert_eq!(error.code(), code, "{error}");
                assert!(error.to_string().contains("nothing was saved"), "{error}");
                let stored = ctx.get_config().expect("config");
                assert!(!stored.has_api_key, "a refused value must not be stored");
            }

            // Leading and trailing whitespace is trimmed, as on every other use of the key.
            let saved = save(&ctx, format!("  {}\n", key()))
                .await
                .expect("a real key with surrounding whitespace");
            assert!(saved.has_api_key);
            let longest = "k".repeat(256);
            save(&ctx, longest)
                .await
                .expect("the documented maximum is accepted");
        });
}
