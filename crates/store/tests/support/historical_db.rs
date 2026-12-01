use std::path::Path;
use rusqlite::Connection;
use store::migrations::MIGRATIONS;

pub fn open_at(path: &Path, version: u32) -> Connection {
    let mut conn = Connection::open(path).expect("old SQLite");
    conn.execute_batch(
        "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,name TEXT,applied_at TEXT);",
    )
    .expect("migration table");
    for step in MIGRATIONS.iter().take_while(|step| step.version <= version) {
        let tx = conn.transaction().expect("transaction");
        (step.apply)(&tx).expect("apply real historical migration");
        tx.execute(
            "INSERT INTO schema_migrations VALUES(?1,?2,'2026-01-01T00:00:00Z')",
            rusqlite::params![step.version, step.name],
        )
        .expect("record migration");
        tx.commit().expect("commit");
    }
    conn
}
