//! 职责：`crates/net` 纯隔离集成测试统一入口，聚合回环回调、源站校验与重试超时测试。
//! 边界与依赖：共享 `noexp_account_gateway` 与 `responses` 测试夹具，不修改进程级代理环境变量。
//! 核心不变量/约束：特性门控的 `account_*`、`ws_proxy` 与 `pi_gateway_proxy` 保持独立测试目标。

#[allow(dead_code)]
#[path = "../../../tests/support/noexp_account_gateway.rs"]
mod noexp_account_gateway;
#[allow(dead_code)]
#[path = "../../../tests/support/responses.rs"]
mod responses;

#[path = "integration_cases/account_callback.rs"]
mod account_callback;
#[path = "integration_cases/gray_origin.rs"]
mod gray_origin;
#[path = "integration_cases/qdrant_keyword.rs"]
mod qdrant_keyword;
#[path = "integration_cases/retry_and_timeout.rs"]
mod retry_and_timeout;
