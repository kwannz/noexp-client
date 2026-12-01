//! Section 7.6 unified `diagnose` self-check orchestrating `HealthProbe` across all subsystems:
//! 1. `store` — SQLite readability & writeability
//! 2. `keychain` — OS keychain availability vs 0600 fallback
//! 3. `gateway` — configured gateway reachability (`sync_gateway_models` / URL check)
//! 4. `memory_palaces` — embedded SQLite / external Qdrant backend connectivity
//! 5. `browser` — local `ego lite` binary availability & version
//! 6. `ssh` — local OpenSSH `ssh -V` presence & configured profiles
//! 7. `plugins` — enabled MCP plugins status & running health
//! 8. `external_cli` — local external coding CLI tools (`claude` / `codex`) availability

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::Utc;

use core::SshManager;
use kernel::{
    AppError, AppResult, BrowserDriver, DiagnoseReport, ErrorClass, HealthCheckItem,
    HealthCheckStatus, HealthProbe, MemoryBackendKind, MemoryStore, ModelClient, PluginHost,
    PluginStatus, SecretLastOp, Store, WorkspaceHost,
};

use crate::wiring::AppContext;

struct StoreHealthProbe {
    store: Arc<dyn Store>,
}

impl HealthProbe for StoreHealthProbe {
    fn name(&self) -> &'static str {
        "store"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let cfg = self.store.get_config_without_secret()?;
            let convs = self.store.list_conversations(None)?;
            // Verify SQLite writeability via a lightweight system run_trace probe entry.
            self.store.append_run_trace(&kernel::RunTraceEvent {
                run_id: format!("diagnose-{}", uuid::Uuid::new_v4().simple()),
                parent_run_id: None,
                conversation_id: "system".to_string(),
                seq: 0,
                ts: Utc::now().to_rfc3339(),
                phase: "idle".to_string(),
                turn: 0,
                attempt: 0,
                step: 0,
                role: None,
                event: "diagnose_store_probe".to_string(),
                error_code: None,
                summary: "Store writeability health probe".to_string(),
            })?;
            Ok(format!(
                "SQLite readable & writable ({} conversations, default model {})",
                convs.len(),
                cfg.default_model
            ))
        })
    }
}

struct KeychainHealthProbe {
    store: Arc<dyn Store>,
}

impl HealthProbe for KeychainHealthProbe {
    fn name(&self) -> &'static str {
        "keychain"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            // Report the last real keychain read/write/delete outcome directly without reading
            // a stale config boolean flag or performing any extra OS keychain read during diagnose.
            match self.store.last_secret_op() {
                SecretLastOp::NotYetAccessed => Ok(
                    "Keychain not yet accessed in this session (no extra probe read performed)"
                        .to_string(),
                ),
                SecretLastOp::Succeeded { op, backend } => Ok(format!(
                    "Last secret {op} succeeded ({backend})"
                )),
                SecretLastOp::Failed {
                    op,
                    error_code,
                    detail,
                } => {
                    let static_code: &'static str = match error_code.as_str() {
                        "STO-010" => "STO-010",
                        "STO-012" => "STO-012",
                        "STO-013" => "STO-013",
                        "STO-014" => "STO-014",
                        "STO-017" => "STO-017",
                        "STO-018" => "STO-018",
                        other => {
                            tracing::warn!(
                                code = "STO-020",
                                original_code = %other,
                                "Reporting unmapped secret error code under STO-020"
                            );
                            "STO-020"
                        }
                    };
                    Err(AppError::coded(
                        static_code,
                        ErrorClass::UserFixable,
                        format!("Last keychain {op} failed ({error_code}): {detail}"),
                    ))
                }
            }
        })
    }
}

struct GatewayHealthProbe {
    store: Arc<dyn Store>,
    model_client: Arc<dyn ModelClient>,
}

impl HealthProbe for GatewayHealthProbe {
    fn name(&self) -> &'static str {
        "gateway"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let cfg = self.store.get_config_without_secret()?;
            if cfg.gateway_base_url.trim().is_empty() {
                return Err(AppError::coded(
                    "NET-020",
                    ErrorClass::UserFixable,
                    "Gateway URL is not configured",
                ));
            }
            let lower_url = cfg.gateway_base_url.trim().to_ascii_lowercase();
            let is_loopback = lower_url.starts_with("http://127.0.0.1")
                || lower_url.starts_with("http://localhost")
                || lower_url.starts_with("http://[::1]");
            if cfg.api_key.trim().is_empty() && !is_loopback {
                return Err(AppError::coded(
                    "NET-021",
                    ErrorClass::UserFixable,
                    "Gateway API key is not configured",
                ));
            }
            let models = self.model_client.sync_gateway_models(&cfg).await?;
            Ok(format!(
                "Gateway reachable ({}, {} models)",
                cfg.gateway_base_url,
                models.len()
            ))
        })
    }
}

struct MemoryPalacesHealthProbe {
    store: Arc<dyn Store>,
    memory: Arc<dyn MemoryStore>,
}

impl HealthProbe for MemoryPalacesHealthProbe {
    fn name(&self) -> &'static str {
        "memory_palaces"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let palaces = self.store.list_palaces()?;
            if palaces.is_empty() {
                return Ok("No memory palaces configured yet".to_string());
            }
            let mut failed: Vec<String> = Vec::new();
            for p in &palaces {
                if let Err(err) = self.memory.list(&p.id, None, None, 1).await {
                    let kind = match p.backend {
                        MemoryBackendKind::EmbeddedSqlite => "sqlite",
                        MemoryBackendKind::Qdrant => "qdrant",
                    };
                    failed.push(format!("{} ({kind}): {}", p.name, err));
                }
            }
            if failed.is_empty() {
                Ok(format!("All {} memory palace backend(s) reachable", palaces.len()))
            } else {
                Err(AppError::coded(
                    "MEM-050",
                    ErrorClass::Transient,
                    format!("Unreachable memory palace(s): {}", failed.join("; ")),
                ))
            }
        })
    }
}

struct BrowserHealthProbe {
    browser: Arc<dyn BrowserDriver>,
}

impl HealthProbe for BrowserHealthProbe {
    fn name(&self) -> &'static str {
        "browser"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let available = self.browser.is_available().await;
            if !available {
                return Err(AppError::coded(
                    "BRW-050",
                    ErrorClass::UserFixable,
                    "ego lite browser binary not found in PATH or ~/.local/bin",
                ));
            }
            self.browser.health_check().await
        })
    }
}

struct SshHealthProbe {
    ssh: Arc<SshManager>,
}

impl HealthProbe for SshHealthProbe {
    fn name(&self) -> &'static str {
        "ssh"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let resolved = drivers::resolve_ssh_binary("ssh");
            let bin_path = std::path::PathBuf::from(&resolved);
            if !bin_path.is_file() {
                return Err(AppError::coded(
                    "SSH-050",
                    ErrorClass::UserFixable,
                    "OpenSSH binary 'ssh' not found in PATH or standard OS locations",
                ));
            }
            let aliases = self.ssh.list_config_aliases()?;
            let profiles = self.ssh.list_profiles().await?;
            Ok(format!(
                "OpenSSH binary ready at {} ({} ~/.ssh/config alias(es), {} saved profile(s))",
                bin_path.display(),
                aliases.len(),
                profiles.len()
            ))
        })
    }
}

struct PluginsHealthProbe {
    store: Arc<dyn Store>,
    mcp_plugin_host: Arc<drivers::McpStdioPluginHost>,
    plugin_host: Option<Arc<dyn PluginHost>>,
}

impl HealthProbe for PluginsHealthProbe {
    fn name(&self) -> &'static str {
        "plugins"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut plugins = self.store.list_plugins()?;
            let mut tampered: Vec<String> = Vec::new();
            for rec in &mut plugins {
                if !rec.manifest.manifest_hash.trim().is_empty()
                    && !rec.manifest.entry_hash.trim().is_empty()
                    && self.mcp_plugin_host.verify_and_enforce_record(rec).await?
                {
                    self.store.upsert_plugin(rec)?;
                }
                if rec.status == PluginStatus::Tampered {
                    tampered.push(rec.manifest.id.clone());
                }
            }
            if !tampered.is_empty() {
                return Err(AppError::coded(
                    "PLG-050",
                    ErrorClass::UserFixable,
                    format!(
                        "Plugin(s) disabled due to file hash mismatch: {}",
                        tampered.join(", ")
                    ),
                ));
            }
            let enabled: Vec<String> = plugins
                .iter()
                .filter(|p| p.status == PluginStatus::Enabled)
                .map(|p| p.manifest.id.clone())
                .collect();
            if enabled.is_empty() {
                return Ok(format!(
                    "No enabled plugins ({} registered total)",
                    plugins.len()
                ));
            }
            if let Some(ref host) = self.plugin_host {
                let items = host.health_check_plugins(&enabled).await?;
                let unhealthy: Vec<String> = items
                    .into_iter()
                    .filter(|item| item.status != HealthCheckStatus::Ok)
                    .map(|item| format!("{}: {}", item.subsystem, item.message))
                    .collect();
                if !unhealthy.is_empty() {
                    return Err(AppError::coded(
                        "PLG-051",
                        ErrorClass::Transient,
                        unhealthy.join("; "),
                    ));
                }
            }
            Ok(format!("{} enabled plugin(s) healthy", enabled.len()))
        })
    }
}

struct ExternalCliHealthProbe {
    workspace_host: Option<Arc<dyn WorkspaceHost>>,
}

impl HealthProbe for ExternalCliHealthProbe {
    fn name(&self) -> &'static str {
        "external_cli"
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let Some(host) = &self.workspace_host else {
                return Ok("External CLI probe standby (WorkspaceHost not attached)".to_string());
            };
            let tools = host.probe_cli_agents().await?;
            let available: Vec<String> = tools
                .iter()
                .filter(|t| t.available)
                .map(|t| match t.version.as_deref() {
                    Some(ver) if !ver.is_empty() => format!("{} ({ver})", t.name),
                    _ => t.name.clone(),
                })
                .collect();
            if available.is_empty() {
                Ok("No optional external coding CLIs (claude/codex) detected in PATH".to_string())
            } else {
                Ok(format!("Detected external CLI(s): {}", available.join(", ")))
            }
        })
    }
}

/// Executes every registered `HealthProbe` sequentially and aggregates a `DiagnoseReport`.
pub async fn run_all_health_probes(ctx: &AppContext) -> AppResult<DiagnoseReport> {
    let probes: Vec<Box<dyn HealthProbe>> = vec![
        Box::new(StoreHealthProbe {
            store: Arc::clone(&ctx.store),
        }),
        Box::new(KeychainHealthProbe {
            store: Arc::clone(&ctx.store),
        }),
        Box::new(GatewayHealthProbe {
            store: Arc::clone(&ctx.store),
            model_client: Arc::clone(&ctx.model_client),
        }),
        Box::new(MemoryPalacesHealthProbe {
            store: Arc::clone(&ctx.store),
            memory: Arc::clone(&ctx.memory) as Arc<dyn MemoryStore>,
        }),
        Box::new(BrowserHealthProbe {
            browser: Arc::clone(&ctx.browser),
        }),
        Box::new(SshHealthProbe {
            ssh: Arc::clone(&ctx.ssh),
        }),
        Box::new(PluginsHealthProbe {
            store: Arc::clone(&ctx.store),
            mcp_plugin_host: Arc::clone(&ctx.mcp_plugin_host),
            plugin_host: ctx.plugin_host.clone(),
        }),
        Box::new(ExternalCliHealthProbe {
            workspace_host: ctx.workspace_host.clone(),
        }),
    ];

    let mut items = Vec::with_capacity(probes.len());
    for probe in probes {
        let name = probe.name().to_string();
        match probe.check().await {
            Ok(message) => items.push(HealthCheckItem {
                subsystem: name,
                status: HealthCheckStatus::Ok,
                message,
                error_code: None,
            }),
            Err(err) => {
                let code = err.code().to_string();
                let status = if matches!(
                    code.as_str(),
                    "STO-010" | "STO-018" | "STO-020" | "NET-021" | "BRW-050"
                ) {
                    HealthCheckStatus::Warn
                } else {
                    HealthCheckStatus::Error
                };
                items.push(HealthCheckItem {
                    subsystem: name,
                    status,
                    message: err.to_string(),
                    error_code: Some(code),
                });
            }
        }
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
