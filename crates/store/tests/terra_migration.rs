// 职责：验证旧版 v019 SQLite 库归档重建后的网关配置不变量（无 `balance_usd` 列、密钥替换通知与网关 URL 校验）及权限模式别名解析。
// 边界与依赖：仅通过公共 `SqliteStore` 与真实临时 SQLite 文件验证持久化契约。
// 核心不变量/约束：旧库数据完整保留于 `.bak.<ts>`；规范库不含 `balance_usd`；非 NOEXP 网关地址一律拒答。

use kernel::{
    GatewayTransport, PermissionMode, ReasoningEffort, DEFAULT_GATEWAY_URL, DEFAULT_MODEL_ID,
};
use rusqlite::Connection;
use store::{SchemaFingerprint, SecretBackendMode, SqliteStore};

#[test]
fn legacy_v19_database_archives_losslessly_rebuilds_without_balance_and_enforces_gateway_replacement(
) {
    let dir = tempfile::tempdir().expect("temporary app");
    let db = dir.path().join("state.sqlite3");
    let conn = Connection::open(&db).expect("seed v19 db");
    conn.execute_batch(
        "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,name TEXT,applied_at TEXT);
         INSERT INTO schema_migrations VALUES(19,'recent_workspaces','2026-01-01T00:00:00Z');
         CREATE TABLE global_config(
             id INTEGER PRIMARY KEY CHECK (id = 1),
             gateway_base_url TEXT NOT NULL,
             api_key TEXT NOT NULL,
             global_user_rules TEXT NOT NULL,
             balance_usd REAL NOT NULL,
             default_model TEXT NOT NULL,
             max_self_heal_retries INTEGER NOT NULL,
             auxiliary_model TEXT,
             commit_model TEXT
         );
         CREATE TABLE conversations(
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             active_model TEXT NOT NULL,
             created_at TEXT NOT NULL,
             updated_at TEXT NOT NULL
         );
         CREATE TABLE message_nodes(
             id TEXT PRIMARY KEY,
             conversation_id TEXT NOT NULL,
             role TEXT NOT NULL,
             model TEXT,
             content TEXT NOT NULL,
             token_usage_json TEXT,
             created_at TEXT NOT NULL
         );
         INSERT INTO global_config(id,gateway_base_url,api_key,global_user_rules,balance_usd,default_model,max_self_heal_retries,auxiliary_model,commit_model)
             VALUES(1,'https://old-provider.invalid/v1','','retain my rules',14.5,'old-model',2,'old-aux','old-commit');
         INSERT INTO conversations(id,title,active_model,created_at,updated_at)
             VALUES('c','previous thread','old-model','2026-01-01','2026-01-01');
         INSERT INTO message_nodes(id,conversation_id,role,model,content,token_usage_json,created_at)
             VALUES('m','c','assistant','old-model','retained answer','{\"promptTokens\":4,\"completionTokens\":0,\"totalTokens\":4,\"costUsd\":0}','2026-01-01');",
    )
    .expect("legacy data");
    drop(conn);

    let app =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("archive & open");
    let notice = app
        .legacy_archive_notice()
        .expect("v019 DB must be archived to .bak");
    assert_eq!(notice.legacy_conversation_count, 1);
    assert_eq!(notice.expected_fingerprint, *SchemaFingerprint::canonical());

    let bak = Connection::open(&notice.backup_path).expect("open archived v19 backup");
    let archived_rules: (String, f64) = bak
        .query_row(
            "SELECT global_user_rules, balance_usd FROM global_config WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("archived global_config");
    assert_eq!(archived_rules, ("retain my rules".into(), 14.5));

    let fresh_cfg = app.get_config().expect("canonical config");
    assert_eq!(fresh_cfg.gateway_base_url, DEFAULT_GATEWAY_URL);
    assert_eq!(fresh_cfg.default_model, DEFAULT_MODEL_ID);
    assert_eq!(fresh_cfg.auxiliary_model.as_deref(), Some(DEFAULT_MODEL_ID));
    assert_eq!(fresh_cfg.commit_model.as_deref(), Some(DEFAULT_MODEL_ID));
    assert!(!fresh_cfg.has_api_key);
    assert!(fresh_cfg.api_key.is_empty());
    assert!(fresh_cfg.api_key_hint.is_none());

    // ACCT-BAL-01: canonical database has no stored balance column or JSON field.
    let fresh_json = serde_json::to_value(&fresh_cfg).expect("config json");
    assert!(fresh_json.get("balanceUsd").is_none(), "{fresh_json}");
    let raw = Connection::open(&db).expect("raw sqlite");
    let columns: Vec<String> = raw
        .prepare("PRAGMA table_info(global_config)")
        .expect("table info")
        .query_map([], |r| r.get::<_, String>(1))
        .expect("columns")
        .collect::<Result<_, _>>()
        .expect("column names");
    assert!(!columns.iter().any(|c| c == "balance_usd"), "{columns:?}");

    // Verify gateway_key_needs_replacement + gateway_migration_notice state transitions.
    raw.execute(
        "UPDATE global_config SET gateway_key_needs_replacement = 1, gateway_migration_notice = 1 WHERE id = 1",
        [],
    )
    .expect("mark key replacement pending");
    drop(raw);

    let pending = app.get_config().expect("pending config");
    assert!(pending.gateway_migration_notice);
    let rejected = app.save_config(&kernel::GlobalConfig {
        gateway_base_url: "https://old-provider.invalid/v1".into(),
        ..pending.clone()
    });
    assert!(rejected.is_err());

    let accepted = app
        .save_config(&kernel::GlobalConfig {
            gateway_migration_notice: false,
            ..pending.clone()
        })
        .expect("save while key needs replacement");
    assert!(accepted.gateway_migration_notice);
    assert!(!accepted.has_api_key);

    let conv = app
        .create_conversation(Some("Canonical thread".into()), None, None)
        .expect("create conversation");
    let replacement = app
        .save_config(&kernel::GlobalConfig {
            api_key: "new-local-fixture".into(),
            gateway_migration_notice: false,
            gateway_transport: GatewayTransport::Http,
            default_reasoning_effort: ReasoningEffort::XHigh,
            ..pending
        })
        .expect("replace key explicitly");
    assert!(!replacement.gateway_migration_notice);
    assert!(replacement.has_api_key);
    assert_eq!(replacement.gateway_transport, GatewayTransport::Http);
    assert_eq!(replacement.default_reasoning_effort, ReasoningEffort::XHigh);

    app.update_conversation_reasoning_effort(&conv.id, ReasoningEffort::Max)
        .expect("save max");
    drop(app);

    let reopened =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
    assert!(reopened.legacy_archive_notice().is_none());
    assert_eq!(
        reopened
            .get_config()
            .expect("persisted config")
            .default_reasoning_effort,
        ReasoningEffort::XHigh
    );
    assert_eq!(
        reopened
            .get_conversation(&conv.id)
            .expect("persisted effort")
            .reasoning_effort,
        ReasoningEffort::Max
    );
}

#[test]
fn legacy_permission_mode_spellings_read_through_the_kernel_alias_table() {
    let dir = tempfile::tempdir().expect("temporary app");
    let db = dir.path().join("state.sqlite3");
    let app = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("app");
    let cases = [
        ("PLAN", PermissionMode::Plan),
        (" AutoEdit ", PermissionMode::Collaborate),
        ("auto_edit", PermissionMode::Collaborate),
        ("supervised", PermissionMode::Collaborate),
        ("Auto", PermissionMode::Yolo),
        ("", PermissionMode::Collaborate),
        ("bogus", PermissionMode::Collaborate),
    ];
    let raw = Connection::open(&db).expect("raw sqlite");
    for (spelling, expected) in cases {
        let conv = app
            .create_conversation(None, None, None)
            .expect("conversation");
        raw.execute(
            "UPDATE conversations SET permission_mode=?1 WHERE id=?2",
            (spelling, &conv.id),
        )
        .expect("legacy row");
        assert_eq!(
            app.get_conversation(&conv.id)
                .expect("read")
                .permission_mode,
            expected,
            "{spelling:?}"
        );
    }
    raw.execute(
        "UPDATE global_config SET default_permission_mode='auto'",
        [],
    )
    .expect("legacy config");
    let cfg = app.get_config().expect("config");
    assert_eq!(cfg.default_permission_mode, PermissionMode::Yolo);
    app.save_config(&cfg).expect("save config");
    let stored: String = raw
        .query_row(
            "SELECT default_permission_mode FROM global_config",
            [],
            |r| r.get(0),
        )
        .expect("stored mode");
    assert_eq!(stored, "yolo");
}
