//! 职责：PE10-LOG-01 验证真实命令失败日志的定位上下文与敏感字段边界。
//! 边界与依赖：真实 AppContext、SQLite 和全局 JSON 日志，仅写临时数据目录。
//! 核心不变量：失败携带 code/command/transport/conversation_id/elapsed_ms，原请求和凭据不入日志。

use app::{AppContext, SecretBackendMode};
use kernel::RunEvent;
use serde_json::{json, Value};
use std::{fs, sync::Arc};

#[path = "../../../tests/support/process_logging.rs"]
mod process_logging;

#[test]
fn command_failure_logs_context_without_request_values() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let logs = process_logging::init(dir.path());
            let ctx = AppContext::open_with_secret_mode(
                dir.path().join("app.db"),
                SecretBackendMode::File,
            )
            .unwrap();
            let error = ctx.dispatch_raw(json!({"cmd":"get_conversation_tree", "args":{
        "conversationId":"missing-conversation", "password":"fixture-private-unprefixed-value"
    }}), Arc::new(|_: RunEvent| {}), true).await.unwrap_err();
            let text = fs::read_dir(logs)
                .unwrap()
                .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
                .collect::<String>();
            assert!(!text.contains("fixture-private-unprefixed-value"));
            let record = text
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .find(|record| record["fields"]["message"] == "Application command failed")
                .expect("the actual command error must be logged");
            let fields = &record["fields"];
            assert_eq!(fields["code"], error.code());
            assert_eq!(fields["command"], "get_conversation_tree");
            assert_eq!(fields["transport"], "http");
            assert_eq!(fields["conversation_id"], "missing-conversation");
            assert!(fields["elapsed_ms"].is_u64());
            assert_eq!(fields["reason"], error.to_string());
            assert!(fields["reason"]
                .as_str()
                .unwrap()
                .contains("unknown field `password`"));
        });
}
