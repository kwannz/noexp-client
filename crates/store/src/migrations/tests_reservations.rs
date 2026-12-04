// 职责：验证 SQLite 迁移版本号的唯一性、严格递增性及与预留版本表的互斥完备性。
// 边界与依赖：属于 `crates/store` 的 `migrations` 单元测试子模块，仅在 `#[cfg(test)]` 下编译。
// 核心不变量/约束：活跃迁移与预留版本并集必须无缝覆盖 `1..=LATEST_SCHEMA_VERSION`，防止分支合入撞号。

use std::collections::HashSet;

use super::*;

#[test]
fn migration_versions_are_unique_disjoint_from_reserved_and_cover_range() {
    let mut active = HashSet::new();
    let mut prev = 0u32;
    for m in MIGRATIONS {
        assert!(
            m.version > prev,
            "MIGRATIONS must be strictly ascending: {} after {}",
            m.version,
            prev
        );
        assert!(
            active.insert(m.version),
            "duplicate active migration v{}",
            m.version
        );
        prev = m.version;
    }
    assert_eq!(
        prev, LATEST_SCHEMA_VERSION,
        "LATEST_SCHEMA_VERSION must match last migration"
    );

    let mut reserved = HashSet::new();
    for (ver, reason) in RESERVED_MIGRATION_VERSIONS {
        assert!(
            !reason.trim().is_empty(),
            "reserved v{ver} must explain its reservation"
        );
        assert!(reserved.insert(*ver), "duplicate reserved migration v{ver}");
        assert!(
            !active.contains(ver),
            "active migration collides with reserved v{ver} ({reason})"
        );
    }

    for v in 1..=LATEST_SCHEMA_VERSION {
        assert!(
            active.contains(&v) || reserved.contains(&v),
            "unaccounted migration version gap v{v}: register in MIGRATIONS or RESERVED_MIGRATION_VERSIONS"
        );
    }

    for (old, name, new) in RENUMBERED {
        assert_ne!(
            old, new,
            "renumbered migration {name} must move to a new version"
        );
        assert!(
            MIGRATIONS
                .iter()
                .any(|m| m.version == *new && m.name == *name),
            "renumbered target v{new} ({name}) must exist in MIGRATIONS"
        );
    }
}
