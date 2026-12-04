//! 职责：提供 MCP 插件清单/入口文件 SHA-256 防篡改校验（Section 6.9 #2）及基于受控 `pi --mode rpc` 的原生 MCP 工具发现与健康探针。
//! 边界与依赖：位于 `crates/app/src/pi`，仅调用 `drivers::pi::PiProcess`（统一走 `spawn_confined` 沙箱）与 `kernel`，零遗留 `McpStdioPluginHost`。
//! 核心不变量/约束：工具发现全在 `Plan` 只读沙箱内通过 `/noexp_mcp_discover` 完成，零模型请求，结束后立即关闭并清理整个子进程组；未信任工具描述统一脱敏截断。

use std::fs;
use std::path::Path;
use std::time::Duration;

use drivers::pi::{PiProcess, PiSessionTarget};
use kernel::pi::sanitize_mcp_identifier;
use kernel::{
    sha256_file, sha256_hex, AppError, AppResult, ErrorClass, GlobalConfig, PermissionMode,
    PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::config::{
    build_launch_spec, build_single_mcp_server_entry, is_allowed_mcp_host_file_path,
    LaunchSpecParams, PiRuntimePaths, PI_PROVIDER_ID,
};

const MAX_PLUGIN_DESCRIPTION_CHARS: usize = 280;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IntegrityCheck {
    Valid,
    Tampered { reason: String },
}

pub(crate) fn compute_manifest_hash(manifest: &PluginManifest) -> String {
    let canonical = json!({
        "id": manifest.id.trim(),
        "name": manifest.name.trim(),
        "version": manifest.version.trim(),
        "description": manifest.description.trim(),
        "command": manifest.command.trim(),
        "args": manifest.args,
        "entryPath": manifest.entry_path.trim(),
        "envAllowlist": manifest.env_allowlist,
    });
    sha256_hex(canonical.to_string().as_bytes())
}

pub(crate) fn is_http_mcp_command(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    trimmed.starts_with("https://")
        || trimmed.starts_with("http://127.0.0.1")
        || trimmed.starts_with("http://localhost")
        || trimmed.starts_with("http://[::1]")
}

fn compute_entry_hash(entry_path: &str, allow_empty: bool) -> AppResult<String> {
    let trimmed = entry_path.trim();
    if trimmed.is_empty() {
        if allow_empty {
            return Ok(String::new());
        }
        return Err(AppError::coded(
            "PLG-002",
            ErrorClass::UserFixable,
            "Plugin manifest requires a non-empty entry_path for integrity checking",
        ));
    }
    sha256_file(Path::new(trimmed)).map_err(|err| {
        AppError::coded(
            "PLG-002",
            ErrorClass::UserFixable,
            format!("Failed to read plugin entry file '{trimmed}': {err}"),
        )
    })
}

pub(crate) fn stamp_manifest_hashes(manifest: &mut PluginManifest) -> AppResult<()> {
    manifest.manifest_hash = compute_manifest_hash(manifest);
    manifest.entry_hash =
        compute_entry_hash(&manifest.entry_path, is_http_mcp_command(&manifest.command))?;
    Ok(())
}

pub(crate) fn verify_manifest_integrity(manifest: &PluginManifest) -> AppResult<IntegrityCheck> {
    if !manifest.manifest_hash.trim().is_empty() {
        let current_manifest_hash = compute_manifest_hash(manifest);
        if current_manifest_hash != manifest.manifest_hash.trim() {
            return Ok(IntegrityCheck::Tampered {
                reason: format!(
                    "Plugin '{}' manifest changed (recorded {}, current {})",
                    manifest.id, manifest.manifest_hash, current_manifest_hash
                ),
            });
        }
    }

    if !manifest.entry_hash.trim().is_empty() {
        match compute_entry_hash(&manifest.entry_path, false) {
            Ok(current_entry_hash) => {
                if current_entry_hash != manifest.entry_hash.trim() {
                    return Ok(IntegrityCheck::Tampered {
                        reason: format!(
                            "Plugin '{}' entry file '{}' changed on disk (recorded {}, current {})",
                            manifest.id,
                            manifest.entry_path,
                            manifest.entry_hash,
                            current_entry_hash
                        ),
                    });
                }
            }
            Err(err) => {
                return Ok(IntegrityCheck::Tampered {
                    reason: format!(
                        "Plugin '{}' entry file '{}' is missing or unreadable: {err}",
                        manifest.id, manifest.entry_path
                    ),
                });
            }
        }
    }

    Ok(IntegrityCheck::Valid)
}

/// Checks manifest/entry SHA-256 on `record`; if tampered, mutates `record` to `Tampered` and returns `true`.
pub(crate) fn enforce_record_integrity(record: &mut PluginRecord) -> AppResult<bool> {
    if record.manifest.manifest_hash.trim().is_empty()
        && record.manifest.entry_hash.trim().is_empty()
    {
        return Ok(false);
    }
    if let IntegrityCheck::Tampered { reason } = verify_manifest_integrity(&record.manifest)? {
        record.status = PluginStatus::Tampered;
        for tool in &mut record.tools {
            tool.auto_approve = false;
        }
        record.last_error = Some(reason);
        return Ok(true);
    }
    Ok(false)
}

pub(crate) fn sanitize_untrusted_plugin_description(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(MAX_PLUGIN_DESCRIPTION_CHARS + 16));
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_control() && !ch.is_whitespace() {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        match ch {
            '<' => cleaned.push('['),
            '>' => cleaned.push(']'),
            other => cleaned.push(other),
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX_PLUGIN_DESCRIPTION_CHARS {
        trimmed.to_string()
    } else {
        let prefix: String = trimmed
            .chars()
            .take(MAX_PLUGIN_DESCRIPTION_CHARS.saturating_sub(1))
            .collect();
        format!("{prefix}…")
    }
}

/// Validates that neither `manifest.entry_path` nor any path-like `manifest.args` targets `<data_dir>`
/// or a sensitive host credential directory (`~/.ssh`, `~/.aws`, `~/.gnupg`, `Keychains`, etc.).
pub(crate) fn validate_mcp_manifest_paths(
    manifest: &PluginManifest,
    data_dir: &Path,
) -> AppResult<()> {
    let home = kernel::home_dir();
    let cwd = std::env::current_dir().ok();
    let entry_trimmed = manifest.entry_path.trim();
    if !entry_trimmed.is_empty() {
        let ep = Path::new(entry_trimmed);
        let resolved = if ep.is_absolute() {
            ep.to_path_buf()
        } else if let Some(ref c) = cwd {
            c.join(ep)
        } else {
            ep.to_path_buf()
        };
        if !is_allowed_mcp_host_file_path(&resolved, data_dir, home.as_deref()) {
            return Err(AppError::coded(
                "PLG-002",
                ErrorClass::UserFixable,
                format!(
                    "Plugin entry_path '{}' targets a protected host credential or application data path",
                    manifest.entry_path
                ),
            ));
        }
    }
    for raw_arg in &manifest.args {
        let trimmed = raw_arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let arg_path = Path::new(trimmed);
        if arg_path.is_absolute() {
            if !is_allowed_mcp_host_file_path(arg_path, data_dir, home.as_deref()) {
                return Err(AppError::coded(
                    "PLG-002",
                    ErrorClass::UserFixable,
                    format!(
                        "Plugin argument '{trimmed}' targets a protected host credential or application data path"
                    ),
                ));
            }
        } else if !trimmed.starts_with('-') {
            if let Some(ref c) = cwd {
                let rel = c.join(trimmed);
                if (rel.exists() || fs::symlink_metadata(&rel).is_ok())
                    && !is_allowed_mcp_host_file_path(&rel, data_dir, home.as_deref())
                {
                    return Err(AppError::coded(
                        "PLG-002",
                        ErrorClass::UserFixable,
                        format!(
                            "Plugin argument '{trimmed}' resolves to a protected host credential or application data path"
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Discovers an MCP server's exposed tools via a short-lived confined `pi --mode rpc` session.
pub(crate) async fn discover_mcp_tools(
    paths: &PiRuntimePaths,
    config: &GlobalConfig,
    manifest: &PluginManifest,
) -> AppResult<Vec<PluginToolInfo>> {
    validate_mcp_manifest_paths(manifest, &paths.data_dir)?;
    paths.ensure_dirs()?;
    let probe_dir = paths
        .data_dir
        .join("pi")
        .join("mcp_probe")
        .join(Uuid::new_v4().simple().to_string());
    fs::create_dir_all(&probe_dir)?;

    let result = discover_mcp_tools_in_dir(paths, config, manifest, &probe_dir).await;
    if let Err(err) = fs::remove_dir_all(&probe_dir) {
        tracing::warn!(
            path = %probe_dir.display(),
            error = %err,
            "Failed to remove temporary MCP probe directory"
        );
    }
    result
}

async fn discover_mcp_tools_in_dir(
    paths: &PiRuntimePaths,
    config: &GlobalConfig,
    manifest: &PluginManifest,
    probe_dir: &Path,
) -> AppResult<Vec<PluginToolInfo>> {
    let server_name = sanitize_mcp_identifier(&manifest.id);
    let entry = build_single_mcp_server_entry(manifest);
    let mut servers = serde_json::Map::new();
    servers.insert(server_name.clone(), entry);
    let mcp_json = json!({ "mcpServers": servers });

    let models_json = json!({
        "providers": {
            PI_PROVIDER_ID: {
                "name": "NOEXP MCP Probe",
                "baseUrl": "http://127.0.0.1:9/v1",
                "api": "openai-responses",
                "apiKey": "probe-unused",
                "models": [{
                    "id": config.default_model,
                    "name": config.default_model,
                    "reasoning": false,
                    "input": ["text"],
                    "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0 },
                    "contextWindow": 128_000,
                    "maxTokens": 4_096
                }]
            }
        }
    });
    let settings_json = json!({
        "defaultProvider": PI_PROVIDER_ID,
        "defaultModel": config.default_model,
        "defaultThinkingLevel": "off",
        "defaultProjectTrust": "never",
        "quietStartup": true,
        "compaction": { "enabled": false },
        "retry": { "enabled": false, "maxRetries": 0 }
    });
    fs::write(
        probe_dir.join("models.json"),
        serde_json::to_vec_pretty(&models_json)?,
    )?;
    fs::write(
        probe_dir.join("settings.json"),
        serde_json::to_vec_pretty(&settings_json)?,
    )?;
    fs::write(
        probe_dir.join("mcp.json"),
        serde_json::to_vec_pretty(&mcp_json)?,
    )?;

    let mut spec = build_launch_spec(LaunchSpecParams {
        paths,
        agent_dir_override: Some(probe_dir.to_path_buf()),
        cwd: paths.scratch_workspace_dir.clone(),
        workspace_root: Some(paths.scratch_workspace_dir.clone()),
        session: PiSessionTarget::Ephemeral,
        mode: PermissionMode::Plan,
        model_id: &config.default_model,
        thinking_level: "off",
        tools: Vec::new(),
        exclude_tools: Vec::new(),
        system_prompt: None,
        append_system_prompts: Vec::new(),
        skills: Vec::new(),
        enable_builtin_mcp: true,
        proxy_port: 9,
    })?;
    if is_http_mcp_command(&manifest.command) {
        spec.sandbox.allow_outbound_network = true;
    }
    let entry_trimmed = manifest.entry_path.trim();
    if !entry_trimmed.is_empty() {
        let ep = Path::new(entry_trimmed);
        if ep.is_file()
            && is_allowed_mcp_host_file_path(ep, &paths.data_dir, kernel::home_dir().as_deref())
        {
            spec.sandbox.read_only_paths.push(ep.to_path_buf());
        }
    }

    let proc = PiProcess::spawn(&spec, None)?;
    let cmd_res = proc
        .send_command(
            "prompt",
            json!({ "message": "/noexp_mcp_discover" }),
            Duration::from_secs(12),
        )
        .await;

    let mut mcp_error_notice: Option<String> = None;
    let mut raw_tools: Option<Vec<Value>> = None;
    while let Ok(Some(ev)) = proc.next_event(Duration::from_millis(60)).await {
        if ev.record_type != "extension_ui_request" {
            continue;
        }
        if ev.raw.get("method").and_then(Value::as_str) != Some("notify") {
            continue;
        }
        let Some(msg) = ev.raw.get("message").and_then(Value::as_str) else {
            continue;
        };
        if msg.contains("MCP servers need attention:") {
            mcp_error_notice = Some(msg.trim().to_string());
        } else if let Ok(parsed) = serde_json::from_str::<Value>(msg) {
            if parsed.get("noexpMcpDiscovery").and_then(Value::as_bool) == Some(true) {
                if let Some(arr) = parsed.get("tools").and_then(Value::as_array) {
                    raw_tools = Some(arr.clone());
                }
            }
        }
    }

    let stderr_tail = proc.stderr_tail();
    proc.shutdown_gracefully(Duration::from_millis(400)).await;
    cmd_res?;

    if let Some(notice) = mcp_error_notice {
        return Err(AppError::coded(
            "PLG-004",
            ErrorClass::Transient,
            format!("{notice} (stderr: {stderr_tail})"),
        ));
    }

    let prefix = format!("mcp__{server_name}__");
    let mut out = Vec::new();
    let items = match raw_tools {
        Some(v) => v,
        None => Vec::new(),
    };
    for item in items {
        let Some(full_name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(tool_name) = full_name.strip_prefix(&prefix) else {
            continue;
        };
        let desc = item
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let schema = item
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
        out.push(PluginToolInfo {
            plugin_id: manifest.id.clone(),
            name: tool_name.to_string(),
            description: sanitize_untrusted_plugin_description(desc),
            input_schema: schema,
            auto_approve: false,
        });
    }
    Ok(out)
}
