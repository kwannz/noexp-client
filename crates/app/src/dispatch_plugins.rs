//! MCP Plugins, Telemetry, and `diagnose` self-check command handlers (`crates/app/src/dispatch_plugins.rs`).

use serde_json::Value;

use drivers::plugin_host::{
    stamp_manifest_hashes, verify_manifest_integrity, IntegrityCheck,
};
use kernel::{
    AppError, AppResult, Command, DiagnoseReport, ErrorClass, PluginManifest, PluginRecord,
    PluginStatus, TelemetryConfig, TelemetryMode, TelemetryPreview,
};
use net::report::{build_telemetry_preview, flush_telemetry};

use crate::diagnose::run_all_health_probes;
use crate::logging::read_recent_log_lines;
use crate::wiring::AppContext;

const MAX_TELEMETRY_TRACE_EVENTS: usize = 200;
const MAX_TELEMETRY_LOG_LINES: usize = 100;

impl AppContext {
    pub async fn dispatch_plugins_and_system(&self, cmd: Command) -> AppResult<Value> {
        let val = match cmd {
            Command::ListPlugins => serde_json::to_value(self.list_plugins()?)?,
            Command::RegisterPluginManifest { manifest } => {
                serde_json::to_value(self.register_plugin_manifest(manifest)?)?
            }
            Command::ApprovePluginStart { plugin_id } => {
                serde_json::to_value(self.approve_plugin_start(&plugin_id).await?)?
            }
            Command::EnablePluginTools { plugin_id } => {
                serde_json::to_value(self.enable_plugin_tools(&plugin_id)?)?
            }
            Command::DisablePlugin { plugin_id } => {
                serde_json::to_value(self.disable_plugin(&plugin_id).await?)?
            }
            Command::DeletePlugin { plugin_id } => {
                serde_json::to_value(self.delete_plugin(&plugin_id).await?)?
            }
            Command::SetPluginToolAutoApprove {
                plugin_id,
                tool_name,
                auto_approve,
            } => serde_json::to_value(self.set_plugin_tool_auto_approve(
                &plugin_id,
                &tool_name,
                auto_approve,
            )?)?,
            Command::GetTelemetryConfig => serde_json::to_value(self.get_telemetry_config()?)?,
            Command::SaveTelemetryConfig { config } => {
                serde_json::to_value(self.save_telemetry_config(config)?)?
            }
            Command::PreviewTelemetryPayload { mode } => {
                serde_json::to_value(self.preview_telemetry_payload(mode)?)?
            }
            Command::FlushTelemetryNow => {
                serde_json::to_value(self.flush_telemetry_now().await?)?
            }
            Command::RunDiagnose => serde_json::to_value(self.run_diagnose().await?)?,
            other => {
                return Err(AppError::InvalidInput(format!(
                    "Unhandled command routed to dispatch_plugins_and_system: {other:?}"
                )));
            }
        };
        Ok(val)
    }

    // --- Section 6.9 MCP Plugin lifecycle (wired to `McpStdioPluginHost`) ---

    pub fn list_plugins(&self) -> AppResult<Vec<PluginRecord>> {
        let mut records = self.store.list_plugins()?;
        for record in &mut records {
            if record.manifest.manifest_hash.trim().is_empty()
                || record.manifest.entry_hash.trim().is_empty()
            {
                continue;
            }
            if let Ok(IntegrityCheck::Tampered { reason }) =
                verify_manifest_integrity(&record.manifest)
            {
                record.status = PluginStatus::Tampered;
                for tool in &mut record.tools {
                    tool.auto_approve = false;
                }
                record.last_error = Some(reason);
                if let Err(err) = self.store.upsert_plugin(record) {
                    tracing::warn!(
                        module = "PLG",
                        code = %err.code(),
                        plugin_id = %record.manifest.id,
                        error = %err,
                        "Failed to persist tampered plugin status during list_plugins"
                    );
                }
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    let host = std::sync::Arc::clone(&self.mcp_plugin_host);
                    let id = record.manifest.id.clone();
                    handle.spawn(async move {
                        if let Err(err) = kernel::PluginHost::stop_plugin(host.as_ref(), &id).await {
                            tracing::warn!(
                                module = "PLG",
                                code = %err.code(),
                                plugin_id = %id,
                                error = %err,
                                "Failed to stop tampered plugin process"
                            );
                        }
                    });
                }
            }
        }
        Ok(records)
    }

    pub fn register_plugin_manifest(&self, mut manifest: PluginManifest) -> AppResult<PluginRecord> {
        if manifest.id.trim().is_empty() || manifest.command.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Plugin manifest requires non-empty id and command".to_string(),
            ));
        }
        stamp_manifest_hashes(&mut manifest)?;
        let record = PluginRecord {
            manifest,
            status: PluginStatus::ManifestPending,
            tools: Vec::new(),
            last_error: None,
            updated_at: String::new(),
        };
        self.store.upsert_plugin(&record)
    }

    pub async fn approve_plugin_start(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let mut record = self.store.get_plugin(plugin_id)?;
        if self
            .mcp_plugin_host
            .verify_and_enforce_record(&mut record)
            .await?
        {
            self.store.upsert_plugin(&record)?;
            return Err(AppError::coded(
                "PLG-010",
                ErrorClass::UserFixable,
                record.last_error.unwrap_or_else(|| {
                    "Plugin manifest or entry file changed since registration.".to_string()
                }),
            ));
        }
        let bg_sink = self.broadcast_sink();
        let bg_id = format!("plugin:{plugin_id}");
        self.background_tracker.upsert_task(
            bg_id.clone(),
            kernel::BackgroundTaskKind::Plugin,
            format!("Plugin: {}", record.manifest.name),
            kernel::BackgroundTaskStatus::Running,
            None,
            None,
            Some(30),
            Some("discovering".to_string()),
            "Starting MCP plugin & discovering tools",
            false,
            Some(plugin_id.to_string()),
            None,
            bg_sink.as_ref(),
        );
        if let Some(ref host) = self.plugin_host {
            let discovered = match host.start_and_discover(&record.manifest).await {
                Ok(tools) => tools,
                Err(err) => {
                    self.background_tracker.finish_task(
                        &bg_id,
                        kernel::BackgroundTaskStatus::Failed,
                        err.to_string(),
                        bg_sink.as_ref(),
                    );
                    return Err(err);
                }
            };
            record.tools = discovered;
        }
        record.status = PluginStatus::ToolsPending;
        record.last_error = None;
        let saved = self.store.upsert_plugin(&record)?;
        self.background_tracker.finish_task(
            &bg_id,
            kernel::BackgroundTaskStatus::Completed,
            format!("Discovered {} tools", saved.tools.len()),
            bg_sink.as_ref(),
        );
        Ok(saved)
    }

    pub fn enable_plugin_tools(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let mut record = self.store.get_plugin(plugin_id)?;
        if let IntegrityCheck::Tampered { reason } = verify_manifest_integrity(&record.manifest)? {
            record.status = PluginStatus::Tampered;
            for tool in &mut record.tools {
                tool.auto_approve = false;
            }
            record.last_error = Some(reason.clone());
            self.store.upsert_plugin(&record)?;
            return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, reason));
        }
        if record.status == PluginStatus::Tampered {
            return Err(AppError::coded(
                "PLG-010",
                ErrorClass::UserFixable,
                "Plugin files changed since registration; re-verify manifest before enabling.",
            ));
        }
        record.status = PluginStatus::Enabled;
        record.last_error = None;
        self.store.upsert_plugin(&record)
    }

    pub async fn disable_plugin(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        if let Some(ref host) = self.plugin_host {
            if let Err(err) = host.stop_plugin(plugin_id).await {
                tracing::warn!(
                    module = "PLG",
                    code = %err.code(),
                    plugin_id = %plugin_id,
                    error = %err,
                    "Failed to stop plugin process during disable"
                );
            }
        }
        let mut record = self.store.get_plugin(plugin_id)?;
        record.status = PluginStatus::Disabled;
        let saved = self.store.upsert_plugin(&record)?;
        let bg_sink = self.broadcast_sink();
        self.background_tracker.finish_task(
            &format!("plugin:{plugin_id}"),
            kernel::BackgroundTaskStatus::Cancelled,
            "Plugin disabled",
            bg_sink.as_ref(),
        );
        Ok(saved)
    }

    pub async fn delete_plugin(&self, plugin_id: &str) -> AppResult<bool> {
        if let Some(ref host) = self.plugin_host {
            if let Err(err) = host.stop_plugin(plugin_id).await {
                tracing::warn!(
                    module = "PLG",
                    code = %err.code(),
                    plugin_id = %plugin_id,
                    error = %err,
                    "Failed to stop plugin process during delete"
                );
            }
        }
        self.store.delete_plugin(plugin_id)
    }

    pub fn set_plugin_tool_auto_approve(
        &self,
        plugin_id: &str,
        tool_name: &str,
        auto_approve: bool,
    ) -> AppResult<PluginRecord> {
        self.store
            .set_plugin_tool_auto_approve(plugin_id, tool_name, auto_approve)
    }

    // --- Section 7.3 Two-Tier Remote Telemetry ---

    pub fn get_telemetry_config(&self) -> AppResult<TelemetryConfig> {
        self.store.get_telemetry_config()
    }

    pub fn save_telemetry_config(&self, config: TelemetryConfig) -> AppResult<TelemetryConfig> {
        self.store.save_telemetry_config(&config)
    }

    pub fn preview_telemetry_payload(
        &self,
        override_mode: Option<TelemetryMode>,
    ) -> AppResult<TelemetryPreview> {
        let cfg = self.store.get_telemetry_config()?;
        let traces = self
            .store
            .list_run_trace(None, None, MAX_TELEMETRY_TRACE_EVENTS)?;
        let log_lines = read_recent_log_lines(&self.data_dir, MAX_TELEMETRY_LOG_LINES);
        build_telemetry_preview(&cfg, &traces, &log_lines, override_mode)
    }

    pub async fn flush_telemetry_now(&self) -> AppResult<bool> {
        let cfg = self.store.get_telemetry_config()?;
        if cfg.mode != TelemetryMode::Off && !cfg.endpoint.trim().is_empty() {
            let stored = self.store.get_config()?;
            core::guard::site_policy::validate_outbound_url(
                &cfg.endpoint,
                Some(&stored.gateway_base_url),
                "NET-040",
                "NET-041",
            )?;
        }
        let traces = self
            .store
            .list_run_trace(None, None, MAX_TELEMETRY_TRACE_EVENTS)?;
        let log_lines = read_recent_log_lines(&self.data_dir, MAX_TELEMETRY_LOG_LINES);
        Ok(flush_telemetry(&cfg, &traces, &log_lines).await)
    }

    // --- Section 7.6 Unified `diagnose` Self-Check ---

    pub async fn run_diagnose(&self) -> AppResult<DiagnoseReport> {
        run_all_health_probes(self).await
    }
}
