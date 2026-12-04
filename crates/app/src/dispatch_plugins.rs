//! 职责：管理受控 `pi` MCP 插件注册、SHA-256 防篡改校验、双步审批启用及 `diagnose` 自检入口（`dispatch_plugins.rs`）。
//! 边界与依赖：位于 `crates/app`，编排 `store::SqliteStore`、`crate::pi::mcp`（受控 `pi --mode rpc` 工具发现）与 `diagnose`。
//! 核心不变量/约束：清单或入口文件变更后一律降级为 `Tampered`（`PLG-010`）并清除自动批准；模型端名称恒为 `mcp__<server>__<tool>`。

use kernel::{
    format_mcp_tool_name, AppError, AppResult, ErrorClass, PluginManifest, PluginRecord,
    PluginStatus,
};

use crate::diagnose::{run_all_health_probes, DiagnoseReport};
use crate::pi::mcp::{
    discover_mcp_tools, enforce_record_integrity, stamp_manifest_hashes,
    validate_mcp_manifest_paths, verify_manifest_integrity, IntegrityCheck,
};
use crate::wiring::AppContext;

#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ListedPlugin {
    #[serde(flatten)]
    pub record: PluginRecord,
    pub enabled_tools: Vec<EnabledPluginTool>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct EnabledPluginTool {
    pub tool_name: String,
    pub model_name: String,
}

impl ListedPlugin {
    fn new(record: PluginRecord) -> Self {
        let enabled_tools = if record.status == PluginStatus::Enabled {
            record
                .tools
                .iter()
                .map(|tool| EnabledPluginTool {
                    tool_name: tool.name.clone(),
                    model_name: format_mcp_tool_name(&record.manifest.id, &tool.name),
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            record,
            enabled_tools,
        }
    }
}

impl AppContext {
    pub fn list_plugins(&self) -> AppResult<Vec<ListedPlugin>> {
        let mut records = self.store.list_plugins()?;
        let mut any_tampered = false;
        for record in &mut records {
            if enforce_record_integrity(record)? {
                any_tampered = true;
                if let Err(err) = self.store.upsert_plugin(record) {
                    tracing::warn!(
                        module = "PLG",
                        code = %err.code(),
                        plugin_id = %record.manifest.id,
                        error = %err,
                        "Failed to persist tampered plugin status during list_plugins"
                    );
                }
            }
        }
        if any_tampered {
            self.pi.evict_idle_processes();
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
        validate_mcp_manifest_paths(&manifest, &self.pi.paths().data_dir)?;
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
        if enforce_record_integrity(&mut record)? {
            self.store.upsert_plugin(&record)?;
            self.pi.evict_idle_processes();
            let detail = record.last_error.unwrap_or_else(|| {
                "Plugin manifest or entry file changed since registration.".to_string()
            });
            return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, detail));
        }
        self.pi.evict_idle_processes();
        let config = self.store.get_config_without_secret()?;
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
        let discovered = match discover_mcp_tools(self.pi.paths(), &config, &record.manifest).await
        {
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
            self.pi.evict_idle_processes();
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
        self.pi.evict_idle_processes();
        Ok(saved)
    }

    pub async fn disable_plugin(&self, plugin_id: &str) -> AppResult<PluginRecord> {
        let mut record = self.store.get_plugin(plugin_id)?;
        record.status = PluginStatus::Disabled;
        let saved = self.store.upsert_plugin(&record)?;
        self.pi.evict_idle_processes();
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
        let deleted = self.store.delete_plugin(plugin_id)?;
        if deleted {
            self.pi.evict_idle_processes();
        }
        Ok(deleted)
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

    pub async fn run_diagnose(&self) -> AppResult<DiagnoseReport> {
        run_all_health_probes(self).await
    }
}
