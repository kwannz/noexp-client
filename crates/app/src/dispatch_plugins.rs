//! MCP Plugins and `diagnose` self-check command handlers (`crates/app/src/dispatch_plugins.rs`).

use drivers::plugin_host::{stamp_manifest_hashes, verify_manifest_integrity, IntegrityCheck};
use kernel::{AppError, AppResult, ErrorClass, PluginManifest, PluginRecord, PluginStatus};

use crate::diagnose::{run_all_health_probes, DiagnoseReport};
use crate::wiring::AppContext;

/// CREAO-06: one plugin as the window lists it — the stored record plus the tools the next run
/// offers the model, so the draft can name a tool exactly as the model sees it.
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ListedPlugin {
    #[serde(flatten)]
    pub record: PluginRecord,
    /// Empty unless the plugin is enabled; the same names `PluginToolSnapshot` freezes at run start.
    pub enabled_tools: Vec<EnabledPluginTool>,
}

/// One enabled plugin tool: the name in its manifest and the name the model calls it by.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct EnabledPluginTool {
    pub tool_name: String,
    pub model_name: String,
}

impl ListedPlugin {
    fn new(record: PluginRecord) -> Self {
        let snapshot = core::tools::PluginToolSnapshot::from_records(std::slice::from_ref(&record));
        let enabled_tools = snapshot
            .tools()
            .iter()
            .map(|tool| EnabledPluginTool {
                tool_name: tool.tool_name.clone(),
                model_name: tool.qualified_name.clone(),
            })
            .collect();
        Self {
            record,
            enabled_tools,
        }
    }
}

impl AppContext {
    // --- Section 6.9 MCP Plugin lifecycle (wired to `McpStdioPluginHost`) ---

    pub fn list_plugins(&self) -> AppResult<Vec<ListedPlugin>> {
        let mut records = self.store.list_plugins()?;
        for record in &mut records {
            if let Some(defect_reason) = self
                .mcp_plugin_host
                .defect_disabled_reason(&record.manifest.id)
            {
                if record.status == PluginStatus::Enabled {
                    record.status = PluginStatus::Disabled;
                    record.last_error = Some(defect_reason);
                    if let Err(err) = self.store.upsert_plugin(record) {
                        tracing::warn!(
                            module = "PLG",
                            code = %err.code(),
                            plugin_id = %record.manifest.id,
                            error = %err,
                            "Failed to persist defect-disabled plugin status during list_plugins"
                        );
                    }
                }
                continue;
            }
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
                        if let Err(err) = kernel::PluginHost::stop_plugin(host.as_ref(), &id).await
                        {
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
        Ok(records.into_iter().map(ListedPlugin::new).collect())
    }

    pub fn register_plugin_manifest(
        &self,
        mut manifest: PluginManifest,
    ) -> AppResult<PluginRecord> {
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
        let saved = self.store.upsert_plugin(&record)?;
        self.mcp_plugin_host.clear_fault_state(&saved.manifest.id);
        Ok(saved)
    }

    pub async fn approve_plugin_start(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let mut record = self.store.get_plugin(plugin_id)?;
        if self
            .mcp_plugin_host
            .verify_and_enforce_record(&mut record)
            .await?
        {
            self.store.upsert_plugin(&record)?;
            let detail = match record.last_error {
                Some(reason) => reason,
                None => "Plugin manifest or entry file changed since registration.".to_string(),
            };
            return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, detail));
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
        let saved = self.store.upsert_plugin(&record)?;
        self.mcp_plugin_host.clear_fault_state(&saved.manifest.id);
        Ok(saved)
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
        self.mcp_plugin_host.clear_fault_state(plugin_id);
        let deleted = self.store.delete_plugin(plugin_id)?;
        Ok(deleted)
    }

    pub fn set_plugin_tool_auto_approve(
        &self,
        plugin_id: &str,
        tool_name: &str,
        auto_approve: bool,
    ) -> AppResult<PluginRecord> {
        let saved = self
            .store
            .set_plugin_tool_auto_approve(plugin_id, tool_name, auto_approve)?;
        Ok(saved)
    }

    // --- Section 7.6 Unified `diagnose` Self-Check ---

    pub async fn run_diagnose(&self) -> AppResult<DiagnoseReport> {
        run_all_health_probes(self).await
    }
}
