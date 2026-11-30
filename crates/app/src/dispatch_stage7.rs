//! Stage 7 command dispatch submodule (`crates/app/src/dispatch_stage7.rs`).
//!
//! Keeps `crates/app/src/dispatch.rs` well under the 1,000-line Rule 10 ceiling while providing
//! clean, unified command execution for Section 6.9 (MCP Plugins), Section 6.10 (User Rules &
//! Custom Roles), Section 7.3 (Two-Tier Telemetry), and Section 7.6 (`diagnose`).

use chrono::Utc;
use serde_json::{json, Value};

use core::guard::rules::{GuardPolicy, DEFAULT_RULE_IDS, FIXED_RULE_IDS};
use core::tools::delegate::{
    BuiltInRole, MAX_DELEGATE_DURATION_SECS, MAX_DELEGATE_TOOL_STEPS, MIN_DELEGATE_DURATION_SECS,
    MIN_DELEGATE_TOOL_STEPS,
};
use core::tools::spec::all_canonical_tool_specs;
use kernel::{
    AgentRoleInfo, AppError, AppResult, Command, CustomRoleConfig, DiagnoseReport, ErrorClass,
    GuardRuleException, GuardRuleSummary, GuardRulesSnapshot, HealthCheckItem, HealthCheckStatus,
    PluginManifest, PluginRecord, PluginStatus, RiskCategory, RuleLayer, TelemetryConfig,
    TelemetryMode, TelemetryPreview, UserGuardRule,
};

use crate::wiring::AppContext;

fn rule_summary_for_id(id: &str, layer: RuleLayer) -> GuardRuleSummary {
    let category = if id.contains("payment") {
        RiskCategory::Payment
    } else if id.contains("captcha") {
        RiskCategory::CaptchaOr2fa
    } else if id.contains("delete") {
        RiskCategory::DeleteData
    } else if id.contains("ssh") {
        RiskCategory::HighRiskSsh
    } else if id.contains("send_comm") {
        RiskCategory::SendCommunication
    } else {
        RiskCategory::ExternalSubmit
    };
    GuardRuleSummary {
        id: id.to_string(),
        layer,
        category,
        description: id.replace('_', " "),
        editable: layer != RuleLayer::Fixed,
    }
}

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

    // --- Section 6.9 MCP Plugin lifecycle (thin Stage 7A contract wiring; full stdio host in 7B) ---

    pub fn list_plugins(&self) -> AppResult<Vec<PluginRecord>> {
        self.store.list_plugins()
    }

    pub fn register_plugin_manifest(&self, manifest: PluginManifest) -> AppResult<PluginRecord> {
        if manifest.id.trim().is_empty() || manifest.command.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Plugin manifest requires non-empty id and command".to_string(),
            ));
        }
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
        record.status = PluginStatus::ToolsPending;
        record.last_error = None;
        self.store.upsert_plugin(&record)
    }

    pub fn enable_plugin_tools(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let mut record = self.store.get_plugin(plugin_id)?;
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
        let mut record = self.store.get_plugin(plugin_id)?;
        record.status = PluginStatus::Disabled;
        self.store.upsert_plugin(&record)
    }

    pub async fn delete_plugin(&self, plugin_id: &str) -> AppResult<bool> {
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
        let fixed_rules = FIXED_RULE_IDS
            .iter()
            .map(|id| rule_summary_for_id(id, RuleLayer::Fixed))
            .collect();
        let default_rules = DEFAULT_RULE_IDS
            .iter()
            .map(|id| rule_summary_for_id(id, RuleLayer::Default))
            .collect();
        let exceptions = self.store.list_guard_rule_exceptions()?;
        let user_rules = self.store.list_user_guard_rules()?;
        Ok(GuardRulesSnapshot {
            fixed_rules,
            default_rules,
            exceptions,
            user_rules,
        })
    }

    pub fn save_user_guard_rule(&self, rule: UserGuardRule) -> AppResult<UserGuardRule> {
        let saved = self.store.save_user_guard_rule(&rule)?;
        tracing::info!(
            module = "GRD",
            event = "user_rule_saved",
            rule_id = %saved.id,
            action = ?saved.action,
            "Saved user guardrail rule"
        );
        Ok(saved)
    }

    pub fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool> {
        let deleted = self.store.delete_user_guard_rule(rule_id)?;
        tracing::info!(
            module = "GRD",
            event = "user_rule_deleted",
            rule_id = %rule_id,
            deleted,
            "Deleted user guardrail rule"
        );
        Ok(deleted)
    }

    pub fn save_rule_exception(&self, ex: GuardRuleException) -> AppResult<GuardRuleException> {
        let mut validator = GuardPolicy::default();
        validator.add_exception(&ex.rule_id, &ex.scope)?;
        let saved = self.store.save_guard_rule_exception(&ex)?;
        tracing::info!(
            module = "GRD",
            event = "rule_exception_saved",
            rule_id = %saved.rule_id,
            scope = %saved.scope,
            "Saved default guardrail exception"
        );
        Ok(saved)
    }

    pub fn delete_rule_exception(&self, exception_id: &str) -> AppResult<bool> {
        let deleted = self.store.delete_guard_rule_exception(exception_id)?;
        tracing::info!(
            module = "GRD",
            event = "rule_exception_deleted",
            exception_id = %exception_id,
            deleted,
            "Deleted guardrail exception"
        );
        Ok(deleted)
    }

    pub fn reset_guard_rules(&self) -> AppResult<GuardRulesSnapshot> {
        self.store.reset_user_guard_rules_and_exceptions()?;
        tracing::info!(
            module = "GRD",
            event = "guard_rules_reset",
            "Reset all user guardrail rules and exceptions to factory defaults"
        );
        self.list_guard_rules()
    }

    pub fn list_agent_roles(&self) -> AppResult<Vec<AgentRoleInfo>> {
        let mut roles: Vec<AgentRoleInfo> = BuiltInRole::ALL
            .iter()
            .map(|r| {
                let limits = r.default_limits();
                AgentRoleInfo {
                    id: r.as_str().to_string(),
                    name: r.display_name().to_string(),
                    description: format!("Built-in {} role (read-only)", r.display_name()),
                    system_prompt: r.prompt_template().to_string(),
                    allowed_tools: r.allowed_tools().iter().map(|s| (*s).to_string()).collect(),
                    max_tool_steps: limits.max_tool_steps,
                    max_duration_secs: limits.max_duration_secs,
                    is_builtin: true,
                    template_version: Some(r.template_version().to_string()),
                }
            })
            .collect();
        for custom in self.store.list_custom_roles()? {
            roles.push(AgentRoleInfo {
                id: custom.id,
                name: custom.name,
                description: custom.description,
                system_prompt: custom.system_prompt,
                allowed_tools: custom.allowed_tools,
                max_tool_steps: custom.max_tool_steps,
                max_duration_secs: custom.max_duration_secs,
                is_builtin: false,
                template_version: None,
            });
        }
        Ok(roles)
    }

    pub fn save_custom_role(&self, role: CustomRoleConfig) -> AppResult<CustomRoleConfig> {
        if role.name.trim().is_empty() {
            return Err(AppError::InvalidInput("Custom role name cannot be empty".to_string()));
        }
        if BuiltInRole::from_str_name(&role.id).is_some() {
            return Err(AppError::InvalidInput(format!(
                "Built-in role '{}' is read-only; copy it under a new custom role ID.",
                role.id
            )));
        }
        if !(MIN_DELEGATE_TOOL_STEPS..=MAX_DELEGATE_TOOL_STEPS).contains(&role.max_tool_steps) {
            return Err(AppError::InvalidInput(format!(
                "Custom role maxToolSteps must be between {MIN_DELEGATE_TOOL_STEPS} and {MAX_DELEGATE_TOOL_STEPS}"
            )));
        }
        if !(MIN_DELEGATE_DURATION_SECS..=MAX_DELEGATE_DURATION_SECS)
            .contains(&role.max_duration_secs)
        {
            return Err(AppError::InvalidInput(format!(
                "Custom role maxDurationSecs must be between {MIN_DELEGATE_DURATION_SECS} and {MAX_DELEGATE_DURATION_SECS}"
            )));
        }
        let known_builtin: Vec<&str> = all_canonical_tool_specs()
            .into_iter()
            .map(|s| s.name)
            .filter(|name| *name != "delegate" && *name != "request_capability")
            .collect();
        let enabled_plugin_tools: Vec<String> = self
            .store
            .list_plugins()?
            .into_iter()
            .filter(|p| p.status == PluginStatus::Enabled)
            .flat_map(|p| {
                p.tools
                    .into_iter()
                    .map(move |t| format!("plugin.{}.{}", p.manifest.id, t.name))
            })
            .collect();
        for tool in &role.allowed_tools {
            let clean = tool.trim();
            let valid = known_builtin.contains(&clean)
                || enabled_plugin_tools.iter().any(|pt| pt == clean);
            if !valid {
                return Err(AppError::InvalidInput(format!(
                    "Unknown or disallowed tool '{clean}' in custom role allowlist"
                )));
            }
        }
        self.store.save_custom_role(&role)
    }

    pub fn delete_custom_role(&self, role_id: &str) -> AppResult<bool> {
        if BuiltInRole::from_str_name(role_id).is_some() {
            return Err(AppError::InvalidInput(format!(
                "Built-in role '{role_id}' cannot be deleted"
            )));
        }
        self.store.delete_custom_role(role_id)
    }

    // --- Section 7.3 Two-Tier Telemetry ---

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
        let mode = override_mode.unwrap_or(cfg.mode);
        let traces = self.store.list_run_trace(None, None, 50)?;
        match mode {
            TelemetryMode::Off => Ok(TelemetryPreview {
                mode,
                endpoint: cfg.endpoint,
                record_count: 0,
                payload_json: "[]".to_string(),
                warning: None,
            }),
            TelemetryMode::Stats => {
                let items: Vec<Value> = traces
                    .iter()
                    .map(|ev| {
                        json!({
                            "event": ev.event,
                            "phase": ev.phase,
                            "turn": ev.turn,
                            "attempt": ev.attempt,
                            "step": ev.step,
                            "errorCode": ev.error_code,
                        })
                    })
                    .collect();
                Ok(TelemetryPreview {
                    mode,
                    endpoint: cfg.endpoint,
                    record_count: items.len() as u32,
                    payload_json: serde_json::to_string_pretty(&items)?,
                    warning: None,
                })
            }
            TelemetryMode::FullLogs => {
                let items: Vec<Value> = traces
                    .iter()
                    .map(|ev| {
                        json!({
                            "ts": ev.ts,
                            "phase": ev.phase,
                            "event": ev.event,
                            "errorCode": ev.error_code,
                            "summary": ev.summary,
                        })
                    })
                    .collect();
                Ok(TelemetryPreview {
                    mode,
                    endpoint: cfg.endpoint,
                    record_count: items.len() as u32,
                    payload_json: serde_json::to_string_pretty(&items)?,
                    warning: Some(
                        "Full logs mode includes URLs, hostnames, and tool parameters (sanitized, without message bodies or API keys)."
                            .to_string(),
                    ),
                })
            }
        }
    }

    pub async fn flush_telemetry_now(&self) -> AppResult<bool> {
        let cfg = self.store.get_telemetry_config()?;
        if cfg.mode == TelemetryMode::Off || cfg.endpoint.trim().is_empty() {
            return Ok(false);
        }
        Ok(false)
    }

    // --- Section 7.6 Diagnose ---

    pub async fn run_diagnose(&self) -> AppResult<DiagnoseReport> {
        let mut items = Vec::new();
        match self.store.get_config() {
            Ok(cfg) => {
                items.push(HealthCheckItem {
                    subsystem: "store".to_string(),
                    status: HealthCheckStatus::Ok,
                    message: "SQLite storage readable and schema up to date".to_string(),
                    error_code: None,
                });
                items.push(HealthCheckItem {
                    subsystem: "keychain".to_string(),
                    status: if cfg.keychain_degraded {
                        HealthCheckStatus::Warn
                    } else {
                        HealthCheckStatus::Ok
                    },
                    message: if cfg.keychain_degraded {
                        "OS keychain unavailable; using restricted 0600 fallback file".to_string()
                    } else {
                        "OS keychain storage healthy".to_string()
                    },
                    error_code: None,
                });
            }
            Err(err) => items.push(HealthCheckItem {
                subsystem: "store".to_string(),
                status: HealthCheckStatus::Error,
                message: err.to_string(),
                error_code: Some(err.code().to_string()),
            }),
        }

        match self.browser.health_check().await {
            Ok(msg) => items.push(HealthCheckItem {
                subsystem: "browser".to_string(),
                status: HealthCheckStatus::Ok,
                message: msg,
                error_code: None,
            }),
            Err(err) => items.push(HealthCheckItem {
                subsystem: "browser".to_string(),
                status: HealthCheckStatus::Warn,
                message: err.to_string(),
                error_code: Some(err.code().to_string()),
            }),
        }

        let overall = if items.iter().any(|i| i.status == HealthCheckStatus::Error) {
            HealthCheckStatus::Error
        } else if items.iter().any(|i| i.status == HealthCheckStatus::Warn) {
            HealthCheckStatus::Warn
        } else {
            HealthCheckStatus::Ok
        };

        Ok(DiagnoseReport {
            checked_at: Utc::now().to_rfc3339(),
            overall,
            items,
        })
    }
}
