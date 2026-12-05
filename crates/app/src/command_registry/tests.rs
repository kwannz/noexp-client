//! 职责：验证统一命令注册表的穷尽性、唯一性、wire tag 一致性及双壳层权限隔离（`desktop_only` / `loopback_peer_only`）。
//! 边界与依赖：归属 `crates/app::command_registry` 测试子模块。
//! 核心不变量/约束：每个 `Command` 变体恰好注册一次，且未知命令恒返回 `AppError::NotFound`。

use super::*;
use serde_json::json;

fn dummy_handler(
    _ctx: &AppContext,
    _cmd: Command,
    _sink: Arc<dyn EventSink>,
    _source: CommandSource,
) -> CommandFuture<'_> {
    Box::pin(async { Ok(Value::Null) })
}

fn no_result(
    dir: &std::path::Path,
) -> Result<result_types::CommandResultBinding, ts_rs::ExportError> {
    result_types::result_binding_of(dir, |_ctx, _cmd, _sink| async { AppResult::Ok(()) })
}

#[test]
fn registry_is_valid_and_indexes_every_command_variant() {
    validate_command_registry().expect("command registry must be valid");
    let wire_names = command_wire_names().expect("wire names");
    let index = command_index().expect("command index initialized");
    assert!(
        wire_names.len() > 100,
        "probe returned {} names",
        wire_names.len()
    );
    assert_eq!(index.len(), wire_names.len());
    for name in wire_names {
        assert!(index.contains_key(name), "'{name}' missing from the index");
    }
}

#[test]
fn missing_or_duplicate_entry_fails_validation_with_app_010() {
    let wire_names = command_wire_names().expect("wire names");
    let err =
        validate_entries(&COMMAND_ENTRIES[1..], wire_names).expect_err("missing entry must fail");
    assert_eq!(err.code(), "APP-010");
    assert!(
        err.to_string()
            .contains("not declared in the command registry"),
        "{err}"
    );

    let dup = [
        CommandEntry {
            name: "get_config",
            handler: dummy_handler,
            available_over_http: true,
            loopback_peer_only: false,
            result_binding: no_result,
        },
        CommandEntry {
            name: "get_config",
            handler: dummy_handler,
            available_over_http: true,
            loopback_peer_only: false,
            result_binding: no_result,
        },
    ];
    let dup_err = validate_entries(&dup, &["get_config"]).expect_err("duplicate must fail");
    assert_eq!(dup_err.code(), "APP-010");
    assert!(
        dup_err
            .to_string()
            .contains("duplicate command name 'get_config'"),
        "{dup_err}"
    );
}

#[test]
fn every_declared_name_is_the_serde_wire_tag_of_its_variant() {
    for entry in COMMAND_ENTRIES {
        match serde_json::from_value::<Command>(json!({ "cmd": entry.name })) {
            Ok(cmd) => assert_eq!(command_name(&cmd), Some(entry.name)),
            Err(err) => {
                let message = err.to_string();
                assert!(
                    !message.contains("unknown variant"),
                    "'{}' is not a Command wire name: {message}",
                    entry.name
                );
            }
        }
    }
}

fn dispatch_over_http(payload: Value) -> AppResult<Value> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("in-memory app context");
        let sink = ctx.broadcast_sink();
        dispatch_raw_command(
            &ctx,
            payload,
            CommandSource::Http {
                loopback_peer: true,
            },
            sink,
        )
        .await
    })
}

#[test]
fn open_noexp_page_is_desktop_only_and_account_status_works_over_http() {
    let err =
        dispatch_over_http(json!({ "cmd": "open_noexp_page", "args": { "page": "purchase" } }))
            .expect_err("the HTTP shell must not reach the launcher");
    assert!(
        matches!(&err, AppError::NotFound(message) if message == "Unknown command: open_noexp_page; send a supported command name, for example get_config, list_conversations or get_conversation_tree"),
        "{err:?}"
    );
    let entry = command_index()
        .expect("command index initialized")
        .get("open_noexp_page")
        .expect("open_noexp_page is declared");
    assert!(!entry.available_over_http);

    let status = dispatch_over_http(json!({ "cmd": "noexp_account_status" }))
        .expect("account status over HTTP");
    assert_eq!(
        status["pages"]["purchase"],
        json!(format!("{}/purchase", kernel::GATEWAY_ORIGIN))
    );
    assert_eq!(
        status["suggestedDeviceName"],
        json!(drivers::suggested_device_name())
    );
    assert!(
        dispatch_over_http(json!({ "cmd": "noexp_account_status", "args": { "x": 1 } })).is_err()
    );
    assert!(matches!(
        dispatch_over_http(json!({ "cmd": "nonexistent_command_xyz" })),
        Err(AppError::NotFound(_))
    ));
}
