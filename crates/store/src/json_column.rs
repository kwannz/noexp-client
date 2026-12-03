//! Decoding of JSON-encoded SQLite columns. Every store read path that turns a
//! `*_json` column into a typed value goes through one of these two functions.

use serde::de::DeserializeOwned;

use kernel::{AppError, AppResult};

/// Decodes a JSON column; on malformed JSON logs `STO-021` with the column name
/// and returns `fallback()`. Use only where a corrupt column must not hide the row.
pub(crate) fn decode_or<T: DeserializeOwned>(
    raw: &str,
    column: &str,
    fallback: impl FnOnce() -> T,
) -> T {
    match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(err) => {
            tracing::warn!(
                code = "STO-021",
                column = column,
                error = %err,
                "Failed to parse JSON column; using fallback value"
            );
            fallback()
        }
    }
}

/// Decodes a JSON column; malformed JSON is a hard `AppError::Storage` naming the column,
/// logged as `STO-044`. Use for columns whose fallback would weaken a rule or a contract.
pub(crate) fn decode_strict<T: DeserializeOwned>(raw: &str, column: &str) -> AppResult<T> {
    serde_json::from_str(raw).map_err(|err| {
        tracing::error!(
            code = "STO-044",
            column = column,
            error = %err,
            "Saved JSON column is unreadable; refusing to read it as a default"
        );
        AppError::Storage(format!("Invalid JSON in {column}: {err}"))
    })
}

#[cfg(test)]
mod tests {
    use rusqlite::params;
    use tempfile::tempdir;

    use crate::SecretBackendMode;
    use crate::SqliteStore;
    use kernel::AppError;

    #[test]
    fn malformed_tags_json_row_reads_back_with_empty_tags() {
        let dir = tempdir().expect("tempdir");
        let store =
            SqliteStore::open_with_secret_mode(dir.path().join("t.db"), SecretBackendMode::File)
                .expect("open store");
        let conv = store
            .create_conversation(Some("corrupt tags".into()), None, None)
            .expect("create conversation");
        store
            .lock_conn()
            .expect("lock")
            .execute(
                "UPDATE conversations SET tags_json = ?1 WHERE id = ?2",
                params!["[\"ok\", not-json", conv.id],
            )
            .expect("corrupt tags_json");

        let read = store
            .get_conversation(&conv.id)
            .expect("row still readable");
        assert_eq!(read.id, conv.id);
        assert!(
            read.tags.is_empty(),
            "malformed tags_json must decode to the empty fallback"
        );
    }

    /// STO-044: a corrupt command rule column must fail the config read (fail closed), never
    /// read back as an empty rule list that silently disables the user's deny rules.
    #[test]
    fn corrupt_command_rule_columns_fail_the_config_read_instead_of_reading_as_no_rules() {
        for column in ["command_deny_prefixes_json", "command_allow_prefixes_json"] {
            let dir = tempdir().expect("tempdir");
            let store = SqliteStore::open_with_secret_mode(
                dir.path().join("t.db"),
                SecretBackendMode::File,
            )
            .expect("open store");
            store
                .lock_conn()
                .expect("lock")
                .execute(
                    &format!("UPDATE global_config SET {column} = ?1 WHERE id = 1"),
                    params!["[\"git push\", not json"],
                )
                .expect("corrupt rule column");

            let err = store
                .get_config()
                .expect_err("an unreadable rule column must not read back as no rules");
            assert_eq!(err.code(), "STO-001", "{column}: {err}");
            assert!(
                err.to_string().contains(&format!("global_config.{column}")),
                "{column}: the error names the unreadable column: {err}"
            );
        }
    }

    #[test]
    fn malformed_plugin_args_json_row_is_a_storage_error() {
        let dir = tempdir().expect("tempdir");
        let store =
            SqliteStore::open_with_secret_mode(dir.path().join("t.db"), SecretBackendMode::File)
                .expect("open store");
        store
            .lock_conn()
            .expect("lock")
            .execute(
                "INSERT INTO plugins (id, name, version, description, command, args_json, entry_path, updated_at)
                 VALUES ('p1', 'p', '1.0.0', 'd', 'node', '{broken', 'index.js', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("insert corrupt plugin row");

        let err = store
            .get_plugin("p1")
            .expect_err("corrupt args_json must fail the read");
        match err {
            AppError::Storage(msg) => assert!(
                msg.contains("plugins.args_json"),
                "message names column: {msg}"
            ),
            other => panic!("expected Storage error, got {other:?}"),
        }
    }
}
