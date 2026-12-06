//! 职责：`crates/app` 纯隔离集成测试统一入口，单次编译共享测试夹具并大幅收敛测试链接体积与耗时。
//! 边界与依赖：集中挂载 `support`、`responses`、`group_chat_peer` 与 Unix `local_sshd`，各子用例使用独立临时目录与环回端口。
//! 核心不变量/约束：修改全局日志订阅器、环境变量或外部脚本直调的测试目标均保留为独立二进制。

#[allow(dead_code)]
mod group_chat_peer;
#[cfg(unix)]
#[allow(dead_code)]
#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;
#[allow(dead_code)]
#[path = "../../../tests/support/responses.rs"]
mod responses;
#[allow(dead_code)]
mod support;

#[path = "integration_cases/api_key_shape.rs"]
mod api_key_shape;
#[path = "integration_cases/approved_workflow_run.rs"]
mod approved_workflow_run;
#[path = "integration_cases/card4_persistent_space_lifecycle.rs"]
mod card4_persistent_space_lifecycle;
#[path = "integration_cases/card4_r14c_r11.rs"]
mod card4_r14c_r11;
#[path = "integration_cases/card55_r10_commit_hooks.rs"]
mod card55_r10_commit_hooks;
#[path = "integration_cases/card55_r15_fanout.rs"]
mod card55_r15_fanout;
#[path = "integration_cases/card55_r15_fanout_verify.rs"]
mod card55_r15_fanout_verify;
#[path = "integration_cases/card55_r3_r4_r10.rs"]
mod card55_r3_r4_r10;
#[path = "integration_cases/card6_modes_roles_r14d.rs"]
mod card6_modes_roles_r14d;
#[path = "integration_cases/card6_r6_r7.rs"]
mod card6_r6_r7;
#[path = "integration_cases/committed_snapshot.rs"]
mod committed_snapshot;
#[path = "integration_cases/diagnose_keychain_truth.rs"]
mod diagnose_keychain_truth;
#[path = "integration_cases/feedback_monitor_dispatch.rs"]
mod feedback_monitor_dispatch;
#[path = "integration_cases/group_chat.rs"]
mod group_chat;
#[path = "integration_cases/group_chat_memory.rs"]
mod group_chat_memory;
#[path = "integration_cases/group_chat_orca_delete.rs"]
mod group_chat_orca_delete;
#[path = "integration_cases/isolated_desktop_profile.rs"]
mod isolated_desktop_profile;
#[path = "integration_cases/local_folder_dev.rs"]
mod local_folder_dev;
#[path = "integration_cases/models_catalog_dispatch.rs"]
mod models_catalog_dispatch;
#[path = "integration_cases/outbound_url_policy.rs"]
mod outbound_url_policy;
#[path = "integration_cases/palace_key_file.rs"]
mod palace_key_file;
#[path = "integration_cases/plan_mode_gate.rs"]
mod plan_mode_gate;
#[path = "integration_cases/plugin_snapshot_freshness.rs"]
mod plugin_snapshot_freshness;
#[path = "integration_cases/project_task_creation.rs"]
mod project_task_creation;
#[path = "integration_cases/r14a_plan_and_prompt.rs"]
mod r14a_plan_and_prompt;
#[path = "integration_cases/r14b_routing_and_effort.rs"]
mod r14b_routing_and_effort;
#[path = "integration_cases/review_active_run.rs"]
mod review_active_run;
#[path = "integration_cases/run_lifecycle.rs"]
mod run_lifecycle;
#[path = "integration_cases/schedule_run_input.rs"]
mod schedule_run_input;
#[path = "integration_cases/schedule_versions.rs"]
mod schedule_versions;
#[cfg(unix)]
#[path = "integration_cases/ssh_host_key_change.rs"]
mod ssh_host_key_change;
#[cfg(unix)]
#[path = "integration_cases/ssh_manual_terminal.rs"]
mod ssh_manual_terminal;
#[cfg(unix)]
#[path = "integration_cases/ssh_remote_dir.rs"]
mod ssh_remote_dir;
#[path = "integration_cases/tasks_todos_dispatch.rs"]
mod tasks_todos_dispatch;
#[path = "integration_cases/turn_checkpoint_plain_folder.rs"]
mod turn_checkpoint_plain_folder;
#[path = "integration_cases/workflows_dispatch.rs"]
mod workflows_dispatch;
#[path = "integration_cases/workspace_contracts.rs"]
mod workspace_contracts;
#[path = "integration_cases/workspace_dispatch.rs"]
mod workspace_dispatch;
