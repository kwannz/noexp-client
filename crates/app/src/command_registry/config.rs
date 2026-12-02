//! Command declarations, config domain: settings, gateway models, diagnostics, run traces, client logs, feedback and monitor figures.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "config";
    direct "get_config", GetConfig {} => |ctx| ctx.get_config()?;
    direct "save_config", SaveConfig { config } => |ctx| ctx.save_config(&config)?;
    direct "list_models", ListModels {} => |ctx| ctx.list_models().await?;
    direct "sync_gateway_models", SyncGatewayModels {} => |ctx| ctx.sync_gateway_models().await?;
    direct "test_gateway_connection", TestGatewayConnection { config } => |ctx| ctx.test_gateway_connection(&config).await?;
    direct "get_run_trace", GetRunTrace { run_id, conversation_id, limit } => |ctx| ctx.get_run_trace(run_id.as_deref(), conversation_id.as_deref(), limit)?;
    direct "report_client_log", ReportClientLog { entry } => |ctx| ctx.report_client_log(&entry)?;
    direct "run_diagnose", RunDiagnose {} => |ctx| ctx.run_diagnose().await?;
    direct "list_startup_cleanup_failures", ListStartupCleanupFailures {} => |ctx| ctx.list_startup_cleanup_failures();
    direct "submit_feedback", SubmitFeedback { title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags } => |ctx| ctx.submit_feedback(title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags)?;
    direct "list_feedback", ListFeedback { status, tag, limit } => |ctx| ctx.list_feedback(status, tag.as_deref(), limit)?;
    direct "update_feedback_status", UpdateFeedbackStatus { feedback_id, status } => |ctx| ctx.update_feedback_status(&feedback_id, status)?;
    direct "get_monitor_dashboard", GetMonitorDashboard { window_hours } => |ctx| ctx.get_monitor_dashboard(window_hours)?;
    direct "get_code_metrics", GetCodeMetrics {} => |ctx| ctx.get_code_metrics()?;
    direct "list_version_milestones", ListVersionMilestones {} => |ctx| ctx.list_version_milestones()?;
}
