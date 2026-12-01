pub mod bridge;
pub mod bridge_monitor;
pub mod bridge_queue;
pub mod bridge_schedules;
pub mod bridge_tasks;
pub mod bridge_workspace;
pub mod preview;

use tauri::Manager;

use app::{
    init_logging, AppContext, InstanceLock, SecretBackendMode, DEFAULT_DB_FILE_NAME,
    DEFAULT_SCHEDULER_POLL_SECS,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .register_uri_scheme_protocol(preview::PREVIEW_SCHEME, |_ctx, _req| {
            preview::build_preview_sandbox_response()
        })
        .setup(|app_handle| {
            let data_dir = app_handle.path().app_data_dir()?;
            if let Err(err) = init_logging(&data_dir) {
                tracing::warn!(
                    code = %err.code(),
                    detail = %err.detail(),
                    "Failed to initialize file logging in desktop shell"
                );
            }
            let instance_lock = InstanceLock::acquire_in_dir(&data_dir)
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
            let _migrated = InstanceLock::migrate_default_legacy_data_if_needed(&data_dir)
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
            let db_path = data_dir.join(DEFAULT_DB_FILE_NAME);
            let secret_mode = SecretBackendMode::from_entrypoint_env()
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
            let ctx = AppContext::open_with_secret_mode(db_path, secret_mode)
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
            let scheduler = tauri::async_runtime::handle().block_on(async {
                // Forward `BackgroundTaskUpdated` plus scheduler-emitted `AskRequired`,
                // `AskResolved`, `Done`, and `Error` events into the Tauri webview.
                ctx.spawn_background_event_forwarder(bridge::make_tauri_event_sink(
                    app_handle.handle().clone(),
                ));
                ctx.start_scheduler(std::time::Duration::from_secs(DEFAULT_SCHEDULER_POLL_SECS))
            });
            app_handle.manage(instance_lock);
            app_handle.manage(scheduler);
            app_handle.manage(ctx);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bridge::get_config,
            bridge::save_config,
            bridge::list_models,
            bridge::sync_gateway_models,
            bridge::test_gateway_connection,
            bridge::list_skills,
            bridge::list_conversations,
            bridge::create_conversation,
            bridge::rename_conversation,
            bridge::update_conversation_model,
            bridge::update_conversation_skill,
            bridge::compact_conversation,
            bridge::delete_conversation,
            bridge::get_conversation_tree,
            bridge::switch_branch,
            bridge::fork_conversation,
            bridge::set_message_muted,
            bridge::get_token_budget,
            bridge::list_compaction_segments,
            bridge::restore_compacted_segment,
            bridge::fetch_stored_output,
            bridge::enhance_prompt,
            bridge::send_message,
            bridge::retry_message_with_model,
            bridge::cancel_run,
            bridge::list_browser_spaces,
            bridge::allocate_browser_space,
            bridge::release_browser_space,
            bridge::pick_browser_element,
            bridge::execute_browser_script,
            bridge::resolve_ask,
            bridge::list_pending_asks,
            bridge::list_ssh_config_aliases,
            bridge::list_ssh_profiles,
            bridge::save_ssh_profile,
            bridge::delete_ssh_profile,
            bridge::connect_ssh_profile,
            bridge::disconnect_ssh_profile,
            bridge::add_ssh_port_forward,
            bridge::cancel_ssh_port_forward,
            bridge::execute_ssh_command,
            bridge::get_run_trace,
            bridge::report_client_log,
            bridge::list_palaces,
            bridge::save_palace,
            bridge::delete_palace,
            bridge::mount_palaces,
            bridge::list_mounted_palaces,
            bridge::list_memories,
            bridge::remember_entry,
            bridge::delete_memory,
            bridge::export_palace,
            bridge::import_palace,
            bridge::rebuild_palace_index,
            bridge::list_browser_profiles,
            bridge::cancel_browser_exec,
            bridge::list_site_permissions,
            bridge::revoke_site_permission,
            bridge::list_conversation_capabilities,
            bridge::revoke_conversation_capability,
            bridge::list_plugins,
            bridge::register_plugin_manifest,
            bridge::approve_plugin_start,
            bridge::enable_plugin_tools,
            bridge::disable_plugin,
            bridge::delete_plugin,
            bridge::set_plugin_tool_auto_approve,
            bridge::list_guard_rules,
            bridge::save_user_guard_rule,
            bridge::delete_user_guard_rule,
            bridge::save_rule_exception,
            bridge::delete_rule_exception,
            bridge::reset_guard_rules,
            bridge::list_agent_roles,
            bridge::save_custom_role,
            bridge::delete_custom_role,
            bridge::run_diagnose,
            bridge_monitor::submit_feedback,
            bridge_monitor::list_feedback,
            bridge_monitor::update_feedback_status,
            bridge_monitor::get_monitor_dashboard,
            bridge_monitor::get_code_metrics,
            bridge_monitor::list_version_milestones,
            bridge_schedules::save_skill,
            bridge_schedules::delete_skill,
            bridge_schedules::export_skills,
            bridge_schedules::import_skills,
            bridge_schedules::update_conversation_tags,
            bridge_schedules::list_schedule_jobs,
            bridge_schedules::save_schedule_job,
            bridge_schedules::delete_schedule_job,
            bridge_schedules::toggle_schedule_job,
            bridge_schedules::run_schedule_job_now,
            bridge_schedules::list_schedule_runs,
            bridge_tasks::list_todos,
            bridge_tasks::save_todo,
            bridge_tasks::delete_todo,
            bridge_tasks::list_work_tasks,
            bridge_tasks::save_work_task,
            bridge_tasks::delete_work_task,
            bridge_workspace::bind_workspace,
            bridge_workspace::get_workspace_status,
            bridge_workspace::create_git_worktree,
            bridge_workspace::get_git_diff,
            bridge_workspace::get_structured_diff,
            bridge_workspace::create_checkpoint,
            bridge_workspace::rollback_checkpoint,
            bridge_workspace::revert_checkpoint_file,
            bridge_workspace::set_conversation_permission,
            bridge_workspace::execute_terminal_command,
            bridge_workspace::cancel_terminal_command,
            bridge_workspace::get_workflow_state,
            bridge_workspace::save_workflow_plan,
            bridge_workspace::approve_workflow_plan,
            bridge_workspace::advance_workflow_stage,
            bridge_workspace::list_background_tasks,
            bridge_workspace::cancel_background_task,
            bridge_workspace::list_workspace_hooks,
            bridge_workspace::approve_workspace_hooks,
            bridge_workspace::generate_commit_message,
            bridge_workspace::generate_branch_name,
            bridge_workspace::commit_workspace_changes,
            bridge_workspace::push_workspace_branch,
            bridge_workspace::start_prompt_fanout,
            bridge_workspace::get_fanout_session,
            bridge_workspace::merge_fanout_branch,
            bridge_workspace::discard_fanout,
            bridge_queue::list_queued_messages,
            bridge_queue::enqueue_message,
            bridge_queue::update_queued_message,
            bridge_queue::delete_queued_message,
            bridge_queue::resume_message_queue,
            bridge_queue::inject_run_message,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        tracing::error!(code = "IPC-001", error = %err, "noexp Desktop failed to start");
    }
}
