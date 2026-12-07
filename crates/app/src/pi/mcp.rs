//! 职责：提供 MCP 插件清单/入口文件 SHA-256 防篡改校验（Section 6.9 #2）及基于受控 `pi --mode rpc` 的原生 MCP 工具发现与健康探针。
//! 边界与依赖：位于 `crates/app/src/pi`，仅调用 `drivers::pi::PiProcess`（统一走 `spawn_confined` 沙箱）与 `kernel`。
//! 核心不变量/约束：缺失或失配哈希一律判定 `Tampered`（fail-closed）；工具发现全在 `Plan` 只读沙箱内完成，结束后立即清理子进程组。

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
    let t = cmd.trim();
    t.starts_with("https://")
        || t.starts_with("http://127.0.0.1")
        || t.starts_with("http://localhost")
        || t.starts_with("http://[::1]")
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
    let recorded_mhash = manifest.manifest_hash.trim();
    if recorded_mhash.is_empty() {
        return Ok(IntegrityCheck::Tampered {
            reason: format!("Plugin '{}' is missing manifest_hash", manifest.id),
        });
    }
    let current_mhash = compute_manifest_hash(manifest);
    if current_mhash != recorded_mhash {
        return Ok(IntegrityCheck::Tampered {
            reason: format!(
                "Plugin '{}' manifest changed (recorded {recorded_mhash}, current {current_mhash})",
                manifest.id
            ),
        });
    }

    let is_http = is_http_mcp_command(&manifest.command);
    let recorded_ehash = manifest.entry_hash.trim();
    if !is_http && recorded_ehash.is_empty() {
        return Ok(IntegrityCheck::Tampered {
            reason: format!("Plugin '{}' is missing entry_hash", manifest.id),
        });
    }
    if !recorded_ehash.is_empty() {
        match compute_entry_hash(&manifest.entry_path, false) {
            Ok(cur) if cur != recorded_ehash => {
                return Ok(IntegrityCheck::Tampered {
                    reason: format!(
                        "Plugin '{}' entry file '{}' changed on disk (recorded {recorded_ehash}, current {cur})",
                        manifest.id, manifest.entry_path
                    ),
                });
            }
            Err(err) => {
                return Ok(IntegrityCheck::Tampered {
                    reason: format!(
                        "Plugin '{}' entry file '{}' is missing or unreadable: {err}",
                        manifest.id, manifest.entry_path
                    ),
                });
            }
            Ok(_) => {}
        }
    }
    Ok(IntegrityCheck::Valid)
}

fn mark_record_tampered(record: &mut PluginRecord, reason: String) {
    record.status = PluginStatus::Tampered;
    for tool in &mut record.tools {
        tool.auto_approve = false;
    }
    record.last_error = Some(reason);
}

/// Checks manifest/entry SHA-256 on `record`; fails closed (`Tampered`, returns `true`) on missing hash, mismatch, or verification error.
pub(crate) fn enforce_record_integrity(record: &mut PluginRecord) -> AppResult<bool> {
    match verify_manifest_integrity(&record.manifest) {
        Ok(IntegrityCheck::Valid) => Ok(false),
        Ok(IntegrityCheck::Tampered { reason }) => {
            mark_record_tampered(record, reason);
            Ok(true)
        }
        Err(err) => {
            mark_record_tampered(record, err.to_string());
            Ok(true)
        }
    }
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
        cleaned.push(match ch {
            '<' => '[',
            '>' => ']',
            other => other,
        });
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
                    format!("Plugin argument '{trimmed}' targets a protected host credential or application data path"),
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
                        format!("Plugin argument '{trimmed}' resolves to a protected host credential or application data path"),
                    ));
                }
            }
        }
    }
    Ok(())
}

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
        tracing::warn!(path = %probe_dir.display(), error = %err, "Failed to remove temporary MCP probe directory");
    }
    result
}

#[allow(clippy::redundant_closure)]
async fn discover_mcp_tools_in_dir(
    paths: &PiRuntimePaths,
    config: &GlobalConfig,
    manifest: &PluginManifest,
    probe_dir: &Path,
) -> AppResult<Vec<PluginToolInfo>> {
    let server_name = sanitize_mcp_identifier(&manifest.id);
    let mut servers = serde_json::Map::new();
    servers.insert(server_name.clone(), build_single_mcp_server_entry(manifest));
    let models_json = json!({
        "providers": { PI_PROVIDER_ID: {
            "name": "NOEXP MCP Probe", "baseUrl": "http://127.0.0.1:9/v1", "api": "openai-responses", "apiKey": "probe-unused",
            "models": [{ "id": config.default_model, "name": config.default_model, "reasoning": false, "input": ["text"],
                "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0 }, "contextWindow": 128_000, "maxTokens": 4_096 }]
        }}
    });
    let settings_json = json!({
        "defaultProvider": PI_PROVIDER_ID, "defaultModel": config.default_model, "defaultThinkingLevel": "off",
        "defaultProjectTrust": "never", "quietStartup": true, "compaction": { "enabled": false }, "retry": { "enabled": false, "maxRetries": 0 }
    });
    for (name, val) in [
        ("models.json", models_json),
        ("settings.json", settings_json),
        ("mcp.json", json!({ "mcpServers": servers })),
    ] {
        fs::write(probe_dir.join(name), serde_json::to_vec_pretty(&val)?)?;
    }

    let spec = build_mcp_probe_launch_spec(paths, probe_dir, &config.default_model, manifest)?;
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
        if ev.record_type != "extension_ui_request"
            || ev.raw.get("method").and_then(Value::as_str) != Some("notify")
        {
            continue;
        }
        let Some(msg) = ev.raw.get("message").and_then(Value::as_str) else {
            continue;
        };
        if msg.contains("MCP servers need attention:") {
            mcp_error_notice = Some(msg.trim().to_string());
        } else if let Ok(parsed) = serde_json::from_str::<Value>(msg) {
            if parsed.get("noexpMcpDiscovery").and_then(Value::as_bool) == Some(true) {
                raw_tools = parsed.get("tools").and_then(Value::as_array).cloned();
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
    for item in raw_tools.unwrap_or_else(|| Vec::new()) {
        let Some(tool_name) = item
            .get("name")
            .and_then(Value::as_str)
            .and_then(|n| n.strip_prefix(&prefix))
        else {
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

fn build_mcp_probe_launch_spec(
    paths: &PiRuntimePaths,
    probe_dir: &Path,
    model_id: &str,
    manifest: &PluginManifest,
) -> AppResult<drivers::pi::PiLaunchSpec> {
    let mut spec = build_launch_spec(LaunchSpecParams {
        paths,
        agent_dir_override: Some(probe_dir.to_path_buf()),
        cwd: paths.scratch_workspace_dir.clone(),
        workspace_root: Some(paths.scratch_workspace_dir.clone()),
        session: PiSessionTarget::Ephemeral,
        mode: PermissionMode::Plan,
        provider: PI_PROVIDER_ID,
        model_id,
        thinking_level: "off",
        tools: Vec::new(),
        exclude_tools: Vec::new(),
        system_prompt: None,
        append_system_prompts: Vec::new(),
        skills: Vec::new(),
        extra_read_only_paths: Vec::new(),
        enable_builtin_mcp: true,
        proxy_port: None,
        proxy_uds_path: None,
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
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdio_mcp_probe_clears_loopback_proxy_port_while_http_mcp_enables_outbound() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = PiRuntimePaths::from_data_dir(&tmp.path().join("data"));
        paths.ensure_dirs().expect("ensure dirs");
        let probe_dir = tmp.path().join("probe");
        fs::create_dir_all(&probe_dir).expect("probe dir");

        let stdio_manifest = PluginManifest {
            id: "stdio-demo".into(),
            name: "Stdio Demo".into(),
            version: "0.1.0".into(),
            description: String::new(),
            command: "node".into(),
            args: vec!["server.mjs".into()],
            entry_path: String::new(),
            env_allowlist: Vec::new(),
            manifest_hash: String::new(),
            entry_hash: String::new(),
        };
        let stdio_spec = build_mcp_probe_launch_spec(
            &paths,
            &probe_dir,
            kernel::DEFAULT_MODEL_ID,
            &stdio_manifest,
        )
        .expect("stdio probe spec");
        assert_eq!(stdio_spec.sandbox.loopback_proxy_port, None);
        assert_eq!(stdio_spec.sandbox.proxy_uds_path, None);
        assert!(!stdio_spec.sandbox.allow_outbound_network);
        assert!(stdio_spec.sandbox.read_only_workspace);

        let run_tmp = tmp.path().join("run_tmp");
        let home = tmp.path().join("home");
        let pi_bin = tmp.path().join("pi");
        fs::create_dir_all(&run_tmp).expect("run_tmp");
        fs::create_dir_all(&home).expect("home");
        fs::write(&pi_bin, b"bin").expect("pi");
        let stdio_bwrap = drivers::pi::build_pi_linux_bwrap_args(
            &stdio_spec.sandbox,
            &run_tmp,
            &home,
            &pi_bin,
            &[],
        )
        .expect("stdio mcp probe bwrap args");
        assert!(stdio_bwrap.iter().any(|a| a == "--unshare-net"));

        let mut http_manifest = stdio_manifest;
        http_manifest.command = "https://mcp.example.com/sse".into();
        let http_spec = build_mcp_probe_launch_spec(
            &paths,
            &probe_dir,
            kernel::DEFAULT_MODEL_ID,
            &http_manifest,
        )
        .expect("http probe spec");
        assert_eq!(http_spec.sandbox.loopback_proxy_port, None);
        assert!(http_spec.sandbox.allow_outbound_network);
        let http_bwrap = drivers::pi::build_pi_linux_bwrap_args(
            &http_spec.sandbox,
            &run_tmp,
            &home,
            &pi_bin,
            &[],
        )
        .expect("http mcp probe bwrap args");
        assert!(!http_bwrap.iter().any(|a| a == "--unshare-net"));
    }
}
