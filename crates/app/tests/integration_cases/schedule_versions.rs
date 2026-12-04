//! 职责：`crates/app` 集成测试用例模块 `schedule_versions`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! CREAO-16: `list_schedule_versions` and `restore_schedule_version` through the command registry
//! on a real SQLite file. A restore that changes the trigger of a job that is on works out the next
//! run from the restored trigger; a stale history is refused; the history survives a restart.

use std::sync::Arc;

use app::{AppContext, SecretBackendMode};
use kernel::{EventSink, RunEvent};
use serde_json::{json, Value};

async fn call(ctx: &AppContext, payload: Value) -> Result<Value, kernel::AppError> {
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    ctx.dispatch_raw(payload, sink, true).await
}

#[test]
fn versions_are_listed_and_restored_through_the_registry() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("versions.db");
        let ctx = AppContext::open_with_secret_mode(&path, SecretBackendMode::File).unwrap();
        let mut job = call(
            &ctx,
            json!({"cmd":"save_schedule_job","args":{"job":{
                "id":"","name":"Release notes","prompt":"First draft",
                "trigger":{"kind":"interval","secs":600},"enabled":true,"tags":["release"],
                "runCount":0,"updatedAt":""
            }}}),
        )
        .await
        .unwrap();
        let id = job["id"].as_str().unwrap().to_string();
        job["prompt"] = json!("Second draft");
        job["trigger"] = json!({"kind":"cron","expr":"0 9 1 1 *"});
        let edited = call(&ctx, json!({"cmd":"save_schedule_job","args":{"job":job}}))
            .await
            .unwrap();
        assert!(edited["nextRunAt"]
            .as_str()
            .unwrap()
            .contains("-01-01T09:00:00"));

        let history = call(
            &ctx,
            json!({"cmd":"list_schedule_versions","args":{"jobId":id}}),
        )
        .await
        .unwrap();
        assert_eq!(history["limit"], 20);
        assert_eq!(history["versions"][0]["revision"], 2);
        assert_eq!(
            history["versions"][1]["definition"]["prompt"],
            "First draft"
        );

        let restored = call(
            &ctx,
            json!({"cmd":"restore_schedule_version",
            "args":{"jobId":id,"revision":1,"expectedRevision":2}}),
        )
        .await
        .unwrap();
        assert_eq!(restored["prompt"], "First draft");
        assert_eq!(restored["trigger"], json!({"kind":"interval","secs":600}));
        assert_eq!(restored["enabled"], true);
        let next = restored["nextRunAt"].as_str().unwrap();
        assert!(
            !next.contains("-01-01T09:00:00"),
            "next run follows the restored interval: {next}"
        );

        let stale = call(
            &ctx,
            json!({"cmd":"restore_schedule_version",
            "args":{"jobId":id,"revision":1,"expectedRevision":2}}),
        )
        .await
        .unwrap_err();
        assert_eq!(stale.code(), "SCH-013");

        drop(ctx);
        let ctx = AppContext::open_with_secret_mode(&path, SecretBackendMode::File).unwrap();
        let history = call(
            &ctx,
            json!({"cmd":"list_schedule_versions","args":{"jobId":id}}),
        )
        .await
        .unwrap();
        assert_eq!(history["versions"].as_array().unwrap().len(), 3);
        assert_eq!(
            history["versions"][0]["definition"]["prompt"],
            "First draft"
        );
        call(
            &ctx,
            json!({"cmd":"delete_schedule_job","args":{"jobId":id}}),
        )
        .await
        .unwrap();
        let gone = call(
            &ctx,
            json!({"cmd":"list_schedule_versions","args":{"jobId":id}}),
        )
        .await
        .unwrap_err();
        assert_eq!(gone.code(), "STO-404");
    });
}
