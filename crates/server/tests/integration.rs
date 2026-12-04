//! 职责：`crates/server` 纯隔离 HTTP/SSE 端到端集成测试统一入口，单次编译共享应用与网关夹具。
//! 边界与依赖：集中挂载 `support`、`responses` 与 `shell`（`support/commands.rs`），每个测试绑定独立随机环回端口与临时数据库。
//! 核心不变量/约束：涉及进程级环境变量变更的 `computer_http_e2e` 保持独立测试目标，不纳入本文件。

#[allow(dead_code)]
#[path = "../../../tests/support/responses.rs"]
mod responses;
#[allow(dead_code)]
#[path = "support/commands.rs"]
mod shell;
#[allow(dead_code)]
#[path = "../../../tests/support/application.rs"]
mod support;

#[path = "integration_cases/audit_protocol_and_api_fixes.rs"]
mod audit_protocol_and_api_fixes;
#[path = "integration_cases/desktop_envelope_contract.rs"]
mod desktop_envelope_contract;
#[path = "integration_cases/dual_shell_parity.rs"]
mod dual_shell_parity;
#[path = "integration_cases/http_shell.rs"]
mod http_shell;
#[path = "integration_cases/monitor_e2e.rs"]
mod monitor_e2e;
#[path = "integration_cases/multitask_full_e2e.rs"]
mod multitask_full_e2e;
#[path = "integration_cases/scheduler_http_e2e.rs"]
mod scheduler_http_e2e;
#[path = "integration_cases/server_lan_and_auth.rs"]
mod server_lan_and_auth;
#[path = "integration_cases/web_monitor_routes.rs"]
mod web_monitor_routes;
#[path = "integration_cases/workflows_background_e2e.rs"]
mod workflows_background_e2e;
#[path = "integration_cases/workspace_http_e2e.rs"]
mod workspace_http_e2e;
