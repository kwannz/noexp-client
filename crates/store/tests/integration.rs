//! 职责：`crates/store` 纯隔离集成测试统一入口，消除重复测试二进制链接开销。
//! 边界与依赖：各子模块均运行于独立临时目录（`SecretBackendMode::File`），零全局环境变量或真实钥匙串副作用。
//! 核心不变量/约束：进程级自派生测试（如 `secret_configuration`）保持独立二进制，不纳入本文件。

#[path = "integration_cases/account_bootstrap.rs"]
mod account_bootstrap;
#[path = "integration_cases/ce04_secret_slot_merge.rs"]
mod ce04_secret_slot_merge;
#[path = "integration_cases/chat_drafts.rs"]
mod chat_drafts;
#[path = "integration_cases/global_search.rs"]
mod global_search;
#[path = "integration_cases/gray_gateway.rs"]
mod gray_gateway;
#[path = "integration_cases/group_members.rs"]
mod group_members;
#[path = "integration_cases/pi_sessions_migration.rs"]
mod pi_sessions_migration;
#[path = "integration_cases/schedule_finish.rs"]
mod schedule_finish;
#[path = "integration_cases/schedule_versions.rs"]
mod schedule_versions;
#[path = "integration_cases/side_chat.rs"]
mod side_chat;
#[path = "integration_cases/terra_migration.rs"]
mod terra_migration;
#[path = "integration_cases/token_budget.rs"]
mod token_budget;
#[path = "integration_cases/trace_order.rs"]
mod trace_order;
