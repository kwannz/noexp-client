//! Stage 7 command dispatch submodule (`crates/app/src/dispatch_stage7.rs`).
//!
//! Keeps `crates/app/src/dispatch.rs` under the 1,000-line Rule 10 ceiling while unifying:
//! - Section 6.9 MCP Plugins (full stdio `PluginHost` injected in 7C)
//! - Section 6.10 User Guard Rules & Custom Roles (via `core::guard::user_rules` & `core::run::stage7_hooks`)
//! - Section 7.3 Two-Tier Remote Telemetry (via `net::report`)
//! - Section 7.6 Unified `diagnose` Self-Check (via `crate::diagnose`)

use serde_json::Value;

use core::guard::user_rules::{
    build_guard_rules_snapshot, delete_rule_exception_with_audit, delete_user_rule_with_audit,
    reset_guard_rules_with_audit, validate_and_save_rule_exception, validate_and_save_user_rule,
};
use core::run::stage7_hooks::{list_all_agent_roles, validate_and_save_custom_role};
use core::tools::delegate::BuiltInRole;
use drivers::plugin_host::{
    stamp_manifest_hashes, verify_manifest_integrity, IntegrityCheck,
};
use kernel::{
    AgentRoleInfo, AppError, AppResult, Command, CustomRoleConfig, DiagnoseReport, ErrorClass,
    GuardRuleException, GuardRulesSnapshot, PluginManifest, PluginRecord, PluginStatus,
    TelemetryConfig, TelemetryMode, TelemetryPreview, UserGuardRule,
};
use net::report::{build_telemetry_preview, flush_telemetry};

use crate::diagnose::run_all_health_probes;
use crate::logging::read_recent_log_lines;
use crate::wiring::AppContext;

const MAX_TELEMETRY_TRACE_EVENTS: usize = 200;
const MAX_TELEMETRY_LOG_LINES: usize = 100;

impl AppContext {
    pub async fn dispatch_stage7(&self, cmd: Command) -> AppResult<Value> {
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
            Command::ListGuardRules => serde_json::to_value(self.list_guard_rules()?)?,
            Command::SaveUserGuardRule { rule } => {
                serde_json::to_value(self.save_user_guard_rule(rule)?)?
            }
            Command::DeleteUserGuardRule { rule_id } => {
                serde_json::to_value(self.delete_user_guard_rule(&rule_id)?)?
            }
            Command::SaveRuleException { exception } => {
                serde_json::to_value(self.save_rule_exception(exception)?)?
            }
            Command::DeleteRuleException { exception_id } => {
                serde_json::to_value(self.delete_rule_exception(&exception_id)?)?
            }
            Command::ResetGuardRules => serde_json::to_value(self.reset_guard_rules()?)?,
            Command::ListAgentRoles => serde_json::to_value(self.list_agent_roles()?)?,
            Command::SaveCustomRole { role } => {
                serde_json::to_value(self.save_custom_role(role)?)?
            }
            Command::DeleteCustomRole { role_id } => {
                serde_json::to_value(self.delete_custom_role(&role_id)?)?
            }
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
                    "Non-Stage7 command routed to dispatch_stage7: {other:?}"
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

    // --- Section 6.10 User Guard Rules & Custom Roles ---

    pub fn list_guard_rules(&self) -> AppResult<GuardRulesSnapshot> {
        build_guard_rules_snapshot(self.store.as_ref())
    }

    pub fn save_user_guard_rule(&self, rule: UserGuardRule) -> AppResult<UserGuardRule> {
        validate_and_save_user_rule(self.store.as_ref(), &rule)
    }

    pub fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool> {
        delete_user_rule_with_audit(self.store.as_ref(), rule_id)
    }

    pub fn save_rule_exception(&self, ex: GuardRuleException) -> AppResult<GuardRuleException> {
        validate_and_save_rule_exception(self.store.as_ref(), &ex)
    }

    pub fn delete_rule_exception(&self, exception_id: &str) -> AppResult<bool> {
        delete_rule_exception_with_audit(self.store.as_ref(), exception_id)
    }

    pub fn reset_guard_rules(&self) -> AppResult<GuardRulesSnapshot> {
        reset_guard_rules_with_audit(self.store.as_ref())
    }

    pub fn list_agent_roles(&self) -> AppResult<Vec<AgentRoleInfo>> {
        list_all_agent_roles(self.store.as_ref())
    }

    pub fn save_custom_role(&self, role: CustomRoleConfig) -> AppResult<CustomRoleConfig> {
        validate_and_save_custom_role(self.store.as_ref(), &role)
    }

    pub fn delete_custom_role(&self, role_id: &str) -> AppResult<bool> {
        if BuiltInRole::from_str_name(role_id).is_some() {
            return Err(AppError::InvalidInput(format!(
                "Built-in role '{role_id}' cannot be deleted"
            )));
        }
        self.store.delete_custom_role(role_id)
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
            let saved_gw = match self.store.get_config() {
                Ok(stored) => Some(stored.gateway_base_url),
                Err(err) => {
                    tracing::warn!(
                        code = err.code(),
                        error = %err,
                        "Failed to read saved gateway config before flush_telemetry_now"
                    );
                    None
                }
            };
            core::guard::site_policy::validate_outbound_url(
                &cfg.endpoint,
                saved_gw.as_deref(),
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
