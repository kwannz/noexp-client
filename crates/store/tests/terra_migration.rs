#[path = "support/historical_db.rs"]
mod historical_db;

use kernel::{
    GatewayTransport, PermissionMode, ReasoningEffort, DEFAULT_GATEWAY_URL, DEFAULT_MODEL_ID,
};
use rusqlite::Connection;
use store::{SecretBackendMode, SqliteStore};

#[test]
fn real_v19_database_migrates_drops_the_stored_balance_and_preserves_historical_model_usage_and_shared_secrets(
) {
    let dir = tempfile::tempdir().expect("temporary app");
    let db = dir.path().join("state.sqlite3");
    let conn = historical_db::open_at(&db, 19);
    conn.execute_batch("INSERT INTO global_config(id,gateway_base_url,api_key,global_user_rules,balance_usd,default_model,max_self_heal_retries,auxiliary_model,commit_model)
        VALUES(1,'https://old-provider.invalid/v1','','retain my rules',14.5,'old-model',2,'old-aux','old-commit');
        INSERT INTO conversations(id,title,active_model,created_at,updated_at) VALUES('c','previous thread','old-model','2026-01-01','2026-01-01');
        INSERT INTO message_nodes(id,conversation_id,role,model,content,token_usage_json,created_at) VALUES('m','c','assistant','old-model','retained answer','{\"promptTokens\":4,\"completionTokens\":0,\"totalTokens\":4,\"costUsd\":0}','2026-01-01');
        INSERT INTO palaces(id,name,updated_at,keyword_only,embedding_model) VALUES('p','existing palace','2026-01-01',0,'old-vector-model');
        INSERT INTO conversation_palace_mounts(conversation_id,palace_id,mounted_at) VALUES('c','p','2026-01-01');").expect("legacy data");
    drop(conn);
    let app =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("migrate app");
    let migrated = app.get_config().expect("config");
    assert_eq!(migrated.gateway_base_url, DEFAULT_GATEWAY_URL);
    assert_eq!(migrated.default_model, DEFAULT_MODEL_ID);
    assert_eq!(migrated.auxiliary_model.as_deref(), Some(DEFAULT_MODEL_ID));
    assert_eq!(migrated.commit_model.as_deref(), Some(DEFAULT_MODEL_ID));
    assert!(migrated.gateway_migration_notice);
    assert!(!migrated.has_api_key);
    assert!(migrated.api_key.is_empty());
    assert!(migrated.api_key_hint.is_none());
    assert_eq!(migrated.global_user_rules, "retain my rules");
    // ACCT-BAL-01: the legacy stored balance (14.5) no longer reaches the client.
    let migrated_json = serde_json::to_value(&migrated).expect("config json");
    assert!(migrated_json.get("balanceUsd").is_none(), "{migrated_json}");
    assert_eq!(
        app.get_conversation("c")
            .expect("current thread")
            .active_model,
        DEFAULT_MODEL_ID
    );
    let historic = app.get_message_node("m").expect("historic result");
    assert_eq!(historic.model.as_deref(), Some("old-model"));
    assert_eq!(
        historic.token_usage.expect("old actual usage").cost_usd,
        Some(0.0)
    );
    let palace = app.get_palace("p").expect("migrated palace");
    app.save_palace(&palace)
        .expect("renaming a migrated palace retains mount");
    assert_eq!(app.list_conversation_palaces("c").expect("mounts").len(), 1);
    let rejected = app.save_config(&kernel::GlobalConfig {
        gateway_base_url: "https://old-provider.invalid/v1".into(),
        ..migrated.clone()
    });
    assert!(rejected.is_err());
    let accepted = app
        .save_config(&kernel::GlobalConfig {
            gateway_migration_notice: false,
            ..migrated.clone()
        })
        .expect("save while key needs replacement");
    assert!(accepted.gateway_migration_notice);
    assert!(!accepted.has_api_key);
    let replacement = app
        .save_config(&kernel::GlobalConfig {
            api_key: "new-local-fixture".into(),
            gateway_migration_notice: false,
            gateway_transport: GatewayTransport::Http,
            default_reasoning_effort: ReasoningEffort::XHigh,
            ..migrated
        })
        .expect("replace key explicitly");
    assert!(!replacement.gateway_migration_notice);
    assert!(replacement.has_api_key);
    assert_eq!(replacement.gateway_transport, GatewayTransport::Http);
    assert_eq!(replacement.default_reasoning_effort, ReasoningEffort::XHigh);
    app.update_conversation_reasoning_effort("c", ReasoningEffort::Max)
        .expect("save max");
    drop(app);
    let reopened =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
    assert_eq!(
        reopened
            .get_config()
            .expect("persisted config")
            .default_reasoning_effort,
        ReasoningEffort::XHigh
    );
    assert_eq!(
        reopened
            .get_conversation("c")
            .expect("persisted effort")
            .reasoning_effort,
        ReasoningEffort::Max
    );
    let raw = Connection::open(db).expect("raw sqlite");
    let legacy_model: String = raw
        .query_row(
            "SELECT embedding_model FROM palaces WHERE id='p'",
            [],
            |r| r.get(0),
        )
        .expect("old index metadata");
    assert_eq!(legacy_model, "old-vector-model");
    // ACCT-BAL-01: the migration drops the column; the other settings in the row stay.
    let columns: Vec<String> = raw
        .prepare("PRAGMA table_info(global_config)")
        .expect("table info")
        .query_map([], |r| r.get::<_, String>(1))
        .expect("columns")
        .collect::<Result<_, _>>()
        .expect("column names");
    assert!(!columns.iter().any(|c| c == "balance_usd"), "{columns:?}");
    let rules: String = raw
        .query_row("SELECT global_user_rules FROM global_config", [], |r| {
            r.get(0)
        })
        .expect("retained rules");
    assert_eq!(rules, "retain my rules");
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
