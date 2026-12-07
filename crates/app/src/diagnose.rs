//! 职责：执行全子系统 HealthProbe 自检，汇总存储、本地凭据、网关与工具状态。
//! 边界与依赖：归属 `crates/app`，编排 `kernel::HealthProbe`、`store::SqliteStore`、`PiRuntime` 与各驱动端口。
//! 核心不变量：凭据探针只报告最近真实操作；网关认证读取最新文件，篡改插件报 PLG-050。

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use chrono::Utc;
use kernel::{
    AppError, AppResult, ErrorClass, HealthCheckItem, HealthCheckStatus, HealthProbe,
    MemoryBackendKind, MemoryStore, PluginStatus, RunTraceEvent, SandboxAvailability,
};
use serde::{Deserialize, Serialize};
use store::SecretLastOp;
use ts_rs::TS;

use crate::wiring::AppContext;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiagnoseReport {
    pub checked_at: String,
    pub overall: HealthCheckStatus,
    pub items: Vec<HealthCheckItem>,
}

type ProbeFuture = Pin<Box<dyn Future<Output = AppResult<String>> + Send>>;

struct FnProbe {
    name: &'static str,
    run: Box<dyn Fn() -> ProbeFuture + Send + Sync>,
}

impl FnProbe {
    fn boxed<F, Fut>(name: &'static str, f: F) -> Box<dyn HealthProbe>
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = AppResult<String>> + Send + 'static,
    {
        Box::new(Self {
            name,
            run: Box::new(move || Box::pin(f())),
        })
    }
}

impl HealthProbe for FnProbe {
    fn name(&self) -> &'static str {
        self.name
    }

    fn check<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        (self.run)()
    }
}

pub async fn run_all_health_probes(ctx: &AppContext) -> AppResult<DiagnoseReport> {
    let store_s = Arc::clone(&ctx.store);
    let store_k = Arc::clone(&ctx.store);
    let store_g = Arc::clone(&ctx.store);
    let model_client = Arc::clone(&ctx.model_client);
    let store_m = Arc::clone(&ctx.store);
    let memory: Arc<dyn MemoryStore> = Arc::clone(&ctx.memory) as Arc<dyn MemoryStore>;
    let browser = Arc::clone(&ctx.browser);
    let ssh = Arc::clone(&ctx.ssh);
    let store_p = Arc::clone(&ctx.store);
    let pi = ctx.pi.clone();

    let probes: Vec<Box<dyn HealthProbe>> = vec![
        FnProbe::boxed("store", move || {
            let store = Arc::clone(&store_s);
            async move {
                let cfg = store.get_config_without_secret()?;
                let convs = store.list_conversations(None)?;
                store.append_run_trace(&RunTraceEvent {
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
            }
        }),
        FnProbe::boxed("keychain", move || {
            let store = Arc::clone(&store_k);
            async move {
                match store.last_secret_op() {
                    SecretLastOp::NotYetAccessed => Ok(
                        "Local credentials not yet accessed in this session (no extra probe read performed)"
                            .to_string(),
                    ),
                    SecretLastOp::Succeeded { op, backend } => {
                        Ok(format!("Last credential {op} succeeded ({backend})"))
                    }
                    SecretLastOp::Failed {
                        op,
                        error_code,
                        detail,
                    } => {
                        let static_code = match error_code.as_str() {
                            "STO-012" => "STO-012",
                            "STO-013" => "STO-013",
                            "STO-014" => "STO-014",
                            "STO-025" => "STO-025",
                            "STO-026" => "STO-026",
                            "STO-028" => "STO-028",
                            other => {
                                tracing::warn!(code = "STO-020", original_code = %other, "Reporting unmapped secret error code under STO-020");
                                "STO-020"
                            }
                        };
                        Err(AppError::coded(
                            static_code,
                            ErrorClass::UserFixable,
                            format!("Last credential {op} failed ({error_code}): {detail}"),
                        ))
                    }
                }
            }
        }),
        FnProbe::boxed("gateway", move || {
            let store = Arc::clone(&store_g);
            let client = Arc::clone(&model_client);
            async move {
                let mut cfg = store.get_config()?;
                crate::pi::credentials::attach_provider_keys(&store, &mut cfg)?;
                let raw_url = cfg.gateway_base_url.trim();
                if raw_url.is_empty() {
                    return Err(AppError::coded(
                        "NET-022",
                        ErrorClass::UserFixable,
                        "Gateway URL is not configured",
                    ));
                }
                let lower = raw_url.to_ascii_lowercase();
                let loopback = lower.starts_with("http://127.0.0.1")
                    || lower.starts_with("http://localhost")
                    || lower.starts_with("http://[::1]");
                let provider_sources = cfg
                    .providers
                    .iter()
                    .filter(|provider| provider.enabled && !provider.api_key.trim().is_empty())
                    .count();
                if cfg.api_key.trim().is_empty() && provider_sources == 0 && !loopback {
                    return Err(AppError::coded(
                        "NET-021",
                        ErrorClass::UserFixable,
                        "Gateway API key is not configured",
                    ));
                }
                let models = client.sync_gateway_models(&cfg).await?;
                Ok(format!(
                    "Gateway reachable ({}, {} model source(s), {} models)",
                    cfg.gateway_base_url,
                    usize::from(!cfg.api_key.trim().is_empty()) + provider_sources,
                    models.len()
                ))
            }
        }),
        FnProbe::boxed("memory_palaces", move || {
            let store = Arc::clone(&store_m);
            let memory = Arc::clone(&memory);
            async move {
                let palaces = store.list_palaces()?;
                if palaces.is_empty() {
                    return Ok("No memory palaces configured yet".to_string());
                }
                let mut failed = Vec::new();
                for p in &palaces {
                    if let Err(err) = memory.list(&p.id, None, None, 1).await {
                        let kind = match p.backend {
                            MemoryBackendKind::EmbeddedSqlite => "sqlite",
                            MemoryBackendKind::Qdrant => "qdrant",
                        };
                        failed.push(format!("{} ({kind}): {err}", p.name));
                    }
                }
                if failed.is_empty() {
                    Ok(format!(
                        "All {} memory palace backend(s) reachable",
                        palaces.len()
                    ))
                } else {
                    Err(AppError::coded(
                        "MEM-050",
                        ErrorClass::Transient,
                        format!("Unreachable memory palace(s): {}", failed.join("; ")),
                    ))
                }
            }
        }),
        FnProbe::boxed("browser", move || {
            let browser = Arc::clone(&browser);
            async move { browser.health_check().await }
        }),
        FnProbe::boxed("ssh", move || {
            let ssh = Arc::clone(&ssh);
            async move {
                let bin_path = PathBuf::from(drivers::resolve_ssh_binary("ssh"));
                if !bin_path.is_file() {
                    return Err(AppError::coded(
                        "SSH-050",
                        ErrorClass::UserFixable,
                        "OpenSSH binary 'ssh' not found in PATH or standard OS locations",
                    ));
                }
                let aliases = ssh.list_config_aliases()?;
                let profiles = ssh.list_profiles().await?;
                Ok(format!(
                    "OpenSSH binary ready at {} ({} ~/.ssh/config alias(es), {} saved profile(s))",
                    bin_path.display(),
                    aliases.len(),
                    profiles.len()
                ))
            }
        }),
        FnProbe::boxed("plugins", move || {
            let store = Arc::clone(&store_p);
            let pi = pi.clone();
            async move {
                let (verified_pi, _ext_path, sandbox_avail) = crate::pi::verify_pi_sidecar_ready()?;
                let pool = pi.pool_telemetry();
                let sandbox_desc = match sandbox_avail {
                    SandboxAvailability::Available => "sandbox=ready".to_string(),
                    SandboxAvailability::Unavailable { reason } => {
                        format!("sandbox=unavailable({reason})")
                    }
                };
                let pi_summary = format!(
                    "pi v{} verified ({sandbox_desc}, pool {}/{})",
                    verified_pi.version, pool.live_processes, pool.max_processes
                );
                let mut plugins = store.list_plugins()?;
                let mut tampered = Vec::new();
                for rec in &mut plugins {
                    if crate::pi::mcp::enforce_record_integrity(rec)? {
                        store.upsert_plugin(rec)?;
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
                let enabled: Vec<_> = plugins
                    .iter()
                    .filter(|p| p.status == PluginStatus::Enabled)
                    .collect();
                if enabled.is_empty() {
                    return Ok(format!(
                        "{pi_summary}; no enabled MCP plugins ({} registered total)",
                        plugins.len()
                    ));
                }
                let cfg = store.get_config_without_secret()?;
                let mut unhealthy = Vec::new();
                for rec in &enabled {
                    if let Err(err) =
                        crate::pi::mcp::discover_mcp_tools(pi.paths(), &cfg, &rec.manifest).await
                    {
                        unhealthy.push(format!("{}: {err}", rec.manifest.id));
                    }
                }
                if !unhealthy.is_empty() {
                    return Err(AppError::coded(
                        "PLG-051",
                        ErrorClass::Transient,
                        unhealthy.join("; "),
                    ));
                }
                Ok(format!(
                    "{pi_summary}; {} enabled MCP plugin(s) healthy",
                    enabled.len()
                ))
            }
        }),
    ];

    let mut items = Vec::with_capacity(probes.len());
    for probe in probes {
        let subsystem = probe.name().to_string();
        match probe.check().await {
            Ok(message) => items.push(HealthCheckItem {
                subsystem,
                status: HealthCheckStatus::Ok,
                message,
                error_code: None,
            }),
            Err(err) => {
                let code = err.code().to_string();
                let status = if matches!(code.as_str(), "STO-020" | "NET-021" | "BRW-050") {
                    HealthCheckStatus::Warn
                } else {
                    HealthCheckStatus::Error
                };
                items.push(HealthCheckItem {
                    subsystem,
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
