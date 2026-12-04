//! 职责：导出按宫殿物理隔离的内嵌 SQLite 记忆库（`EmbeddedSqliteMemoryStore`）与 `0600` 密钥存储（`PalaceSecretStore`）。
//! 边界与依赖：位于 `crates/store/src/memory`，实现聚合于 `embedded.rs`。
//! 核心不变量/约束：外部宫殿密钥仅经 `embedded.rs` 调用 `for_file_backend` 落盘，符合 `ADR-017`。

mod embedded;

#[cfg(test)]
mod tests;

pub use embedded::{sanitize_palace_file_stem, EmbeddedSqliteMemoryStore, PalaceSecretStore};
