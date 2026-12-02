pub mod bridge;
pub mod bridge_computer;
pub mod bridge_computer_stop;
pub mod bridge_files;
mod bridge_memory;
pub mod bridge_monitor;
pub mod bridge_queue;
pub mod bridge_schedules;
pub mod bridge_tasks;
mod bridge_workspace;
mod desktop_update;
pub mod preview;

use tauri::Manager;

use app::{init_logging, DesktopProfile, SecretBackendMode, DEFAULT_SCHEDULER_POLL_SECS};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let override_dir = std::env::var_os("NOEXP_DATA_DIR");
    let mut shell = tauri::generate_context!();
    if override_dir.is_some() {
        for window in &mut shell.config_mut().app.windows {
            window.incognito = true;
        }
    }
    let mut builder = tauri::Builder::default();
    if let Some(key) = desktop_update::public_key() {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().pubkey(key).build());
    }
    let builder = builder
        .plugin(bridge_computer_stop::plugin())
        .register_uri_scheme_protocol(preview::PREVIEW_SCHEME, |_ctx, _req| {
            preview::build_preview_sandbox_response()
        })
        .setup(move |app_handle| {
            // ADR-016: the bundle identifier names the data directory Tauri resolves; it must be
            // the identifier this build was compiled for, or gray and official data would mix.
            let identifier = &app_handle.config().identifier;
            if identifier != kernel::APP_IDENTIFIER {
                return Err(kernel::AppError::Storage(format!(
                    "This build expects the application identifier {}, but its bundle says {identifier}",
                    kernel::APP_IDENTIFIER
                )).into());
            }
            let profile = DesktopProfile::resolve(override_dir, || {
                app_handle.path().app_data_dir().map_err(|err| {
                    kernel::AppError::Storage(format!(
                        "Cannot resolve desktop data directory: {err}"
                    ))
                })
            })?;
            init_logging(profile.root())?;
            let (instance_lock, ctx) = profile.open(SecretBackendMode::from_entrypoint_env)?;
            let scheduler = tauri::async_runtime::handle().block_on(async {
                // Forward `BackgroundTaskUpdated` plus scheduler-emitted `AskRequired`,
                // `AskResolved`, `Done`, and `Error` events into the Tauri webview.
                ctx.spawn_background_event_forwarder(bridge::make_tauri_event_sink(
                    app_handle.handle().clone(),
                ));
                ctx.start_scheduler(std::time::Duration::from_secs(DEFAULT_SCHEDULER_POLL_SECS))
            });
            app_handle.manage(desktop_update::Updates::new(&ctx.data_dir));
            app_handle.manage(instance_lock);
            app_handle.manage(scheduler);
            app_handle.manage(ctx);
            bridge_computer_stop::register(app_handle.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            desktop_update::desktop_update_info,
            desktop_update::desktop_set_update_source,
            desktop_update::desktop_check_update,
            desktop_update::desktop_install_update,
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
            bridge::save_conversation_draft,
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
            bridge::list_group_bots,
            bridge::save_group_bots,
            bridge::send_group_message,
            bridge::cancel_group_round,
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
            bridge::bind_conversation_ssh,
            bridge::get_run_trace,
            bridge::report_client_log,
            bridge_memory::list_palaces,
            bridge_memory::save_palace,
            bridge_memory::delete_palace,
            bridge_memory::mount_palaces,
            bridge_memory::list_mounted_palaces,
            bridge_memory::list_memories,
            bridge_memory::remember_entry,
            bridge_memory::delete_memory,
            bridge_memory::export_palace,
            bridge_memory::import_palace,
            bridge_memory::rebuild_palace_index,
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
            bridge_files::browse_local_directories,
            bridge_files::pick_native_folder,
            bridge_files::list_workspace_entries,
            bridge_files::read_workspace_file,
            bridge_files::write_workspace_file,
            bridge_files::mutate_workspace_entry,
            bridge_files::init_workspace_git,
            bridge_workspace::bind_workspace,
            bridge_workspace::create_workspace,
            bridge_workspace::reveal_workspace,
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
            bridge_computer::get_computer_status,
            bridge_computer::list_computer_windows,
            bridge_computer::snapshot_computer,
            bridge_computer::execute_computer_action,
            bridge_computer::capture_computer_screenshot,
            bridge_computer_stop::stop_computer_control,
        ]);

    if let Err(err) = builder.run(shell) {
        tracing::error!(code = "IPC-001", error = %err, "noexp Desktop failed to start");
    }
}
