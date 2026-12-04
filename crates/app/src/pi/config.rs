//! 职责：管理 `pi` 侧车目录布局、内置扩展/二进制定位、受控 `--agent-dir/{models,settings,mcp}.json` 生成以及 `PiLaunchSpec` 组装。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `drivers::pi`、`store::SqliteStore` 与 `kernel`，绝不读取未信任工作区 `.pi/mcp.json`。
//! 核心不变量/约束：`defaultProjectTrust` 恒锁定 `"never"`；`retry.enabled` 与 `cacheWarming` 恒关闭；当 `NOEXP_PI_BIN` 未设时仅解析打包侧车路径并强制校验 SHA-256。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use drivers::pi::{
    current_pi_platform_key, embedded_pi_manifest, probe_pi_sandbox_availability,
    resolve_and_verify_pi_binary, PiBinaryVerification, PiLaunchSpec, PiSandboxPolicy,
    PiSessionTarget, VerifiedPiBinary,
};
use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, PermissionMode, PluginRecord, PluginStatus,
    ReasoningEffort, SandboxAvailability, Skill, DEFAULT_MODEL_ID,
};
use serde_json::{json, Value};
use store::SqliteStore;

pub const PI_PROVIDER_ID: &str = "noexp";

/// Managed filesystem directories under `<data_dir>/pi/`.
#[derive(Debug, Clone)]
pub struct PiRuntimePaths {
    pub data_dir: PathBuf,
    pub agent_dir: PathBuf,
    pub sessions_dir: PathBuf,
    pub skills_dir: PathBuf,
    pub scratch_workspace_dir: PathBuf,
}

impl PiRuntimePaths {
    pub fn from_data_dir(data_dir: &Path) -> Self {
        let pi_root = data_dir.join("pi");
        Self {
            data_dir: data_dir.to_path_buf(),
            agent_dir: pi_root.join("agent"),
            sessions_dir: pi_root.join("sessions"),
            skills_dir: pi_root.join("skills"),
            scratch_workspace_dir: pi_root.join("scratch"),
        }
    }

    pub fn ensure_dirs(&self) -> AppResult<()> {
        fs::create_dir_all(&self.agent_dir)?;
        fs::create_dir_all(&self.sessions_dir)?;
        fs::create_dir_all(&self.skills_dir)?;
        fs::create_dir_all(&self.scratch_workspace_dir)?;
        Ok(())
    }

    pub fn conversation_session_path(&self, conversation_id: &str) -> PathBuf {
        let path = store::conversation_session_jsonl_path(&self.sessions_dir, conversation_id);
        if let Some(parent) = path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                tracing::warn!(path = %parent.display(), error = %err, "Failed to pre-create pi conversation session dir");
            }
        }
        path
    }

    pub fn group_bot_session_path(&self, conversation_id: &str, bot_id: &str) -> PathBuf {
        let path = store::group_bot_session_jsonl_path(&self.sessions_dir, conversation_id, bot_id);
        if let Some(parent) = path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                tracing::warn!(path = %parent.display(), error = %err, "Failed to pre-create pi group-bot session dir");
            }
        }
        path
    }
}

fn compile_time_repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

/// Locates bundled `sidecar/pi-extension/noexp.ts` from app bundle resources or workspace tree.
pub fn resolve_bundled_extension_path() -> AppResult<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(
                exe_dir
                    .join("sidecar")
                    .join("pi-extension")
                    .join("noexp.ts"),
            );
            if let Some(contents_dir) = exe_dir.parent() {
                candidates.push(
                    contents_dir
                        .join("Resources")
                        .join("sidecar")
                        .join("pi-extension")
                        .join("noexp.ts"),
                );
            }
        }
    }
    candidates.push(
        compile_time_repo_root()
            .join("sidecar")
            .join("pi-extension")
            .join("noexp.ts"),
    );
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("sidecar").join("pi-extension").join("noexp.ts"));
    }

    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(AppError::coded(
        "PI-020",
        ErrorClass::Bug,
        "Bundled first-party pi extension (sidecar/pi-extension/noexp.ts) not found",
    ))
}

/// Locates the pinned bundled `pi` binary when `NOEXP_PI_BIN` is unset so SHA-256 verification
/// runs cleanly in both production and `NOEXP_TEST_MODE=1` without scanning user `PATH`.
pub fn resolve_packaged_pi_override() -> AppResult<(Option<PathBuf>, Vec<PathBuf>)> {
    let repo_root = compile_time_repo_root();
    let search_roots = vec![repo_root.clone()];
    if kernel::env::PI_BIN.get().is_some() {
        return Ok((None, search_roots));
    }

    let Some(platform_key) = current_pi_platform_key() else {
        return Ok((None, search_roots));
    };
    let manifest = embedded_pi_manifest();
    let Some(asset) = manifest.assets.get(platform_key) else {
        return Ok((None, search_roots));
    };

    let sidecar_exe = if cfg!(windows) {
        "noexp-pi.exe"
    } else {
        "noexp-pi"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join(sidecar_exe));
            candidates.push(exe_dir.join("pi").join("package").join(&asset.binary));
            if let Some(contents) = exe_dir.parent() {
                candidates.push(
                    contents
                        .join("Resources")
                        .join("pi")
                        .join("package")
                        .join(&asset.binary),
                );
            }
        }
    }
    candidates.push(
        repo_root
            .join("third_party")
            .join("pi")
            .join("dist")
            .join(platform_key)
            .join("package")
            .join(&asset.binary),
    );
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("third_party")
                .join("pi")
                .join("dist")
                .join(platform_key)
                .join("package")
                .join(&asset.binary),
        );
    }

    let explicit = candidates.into_iter().find(|p| p.is_file());
    Ok((explicit, search_roots))
}

/// Verifies that the `pi` binary, bundled extension, and host sandbox are ready (`diagnose`).
pub fn verify_pi_sidecar_ready() -> AppResult<(VerifiedPiBinary, PathBuf, SandboxAvailability)> {
    let ext = resolve_bundled_extension_path()?;
    let (explicit, roots) = resolve_packaged_pi_override()?;
    let verified = resolve_and_verify_pi_binary(
        explicit.as_deref(),
        &roots,
        &PiBinaryVerification::EmbeddedManifest,
    )?;
    let sandbox = probe_pi_sandbox_availability();
    Ok((verified, ext, sandbox))
}

pub fn thinking_level_str(effort: ReasoningEffort, enable_thinking: bool) -> &'static str {
    match effort {
        ReasoningEffort::Default => {
            if enable_thinking {
                "medium"
            } else {
                "off"
            }
        }
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
        ReasoningEffort::XHigh => "xhigh",
        ReasoningEffort::Max => "max",
    }
}

fn atomic_write_json(target: &Path, value: &Value) -> AppResult<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    if let Ok(existing) = fs::read(target) {
        if existing == bytes {
            return Ok(());
        }
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.{}.tmp",
        target.file_name().and_then(|s| s.to_str()).unwrap_or("cfg"),
        uuid::Uuid::new_v4().simple()
    ));
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, target)?;
    Ok(())
}

/// Prepared managed agent profile directory + content fingerprint (`mcp.json` + `instructions`).
pub struct SyncedAgentProfile {
    pub agent_dir: PathBuf,
    pub has_enabled_mcp: bool,
    pub any_tampered: bool,
}

/// Writes `<agent_dir>/{models.json, settings.json, mcp.json}` from SQLite state; returns `has_enabled_mcp`.
pub fn sync_managed_agent_dir(
    paths: &PiRuntimePaths,
    store: &SqliteStore,
    config: &GlobalConfig,
    proxy_base_url: &str,
    extra_model_ids: &[&str],
) -> AppResult<bool> {
    Ok(
        sync_managed_agent_profile(paths, store, config, proxy_base_url, extra_model_ids, None)?
            .has_enabled_mcp,
    )
}

/// Writes a content-addressed managed agent profile directory isolating `models.json` (`samplingParams.instructions`)
/// and `mcp.json` across concurrent runs and invalidating warm pool entries when plugins/instructions change.
pub fn sync_managed_agent_profile(
    paths: &PiRuntimePaths,
    store: &SqliteStore,
    config: &GlobalConfig,
    proxy_base_url: &str,
    extra_model_ids: &[&str],
    top_level_instructions: Option<&str>,
) -> AppResult<SyncedAgentProfile> {
    paths.ensure_dirs()?;

    let mut plugins = store.list_plugins()?;
    let mut any_tampered = false;
    for rec in &mut plugins {
        if rec.status == PluginStatus::Enabled && super::mcp::enforce_record_integrity(rec)? {
            any_tampered = true;
            if let Err(err) = store.upsert_plugin(rec) {
                tracing::warn!(
                    module = "PLG",
                    code = %err.code(),
                    plugin_id = %rec.manifest.id,
                    error = %err,
                    "Failed to persist tampered plugin status before syncing mcp.json"
                );
            }
        }
    }
    let (mcp_json, has_enabled_mcp) = build_managed_mcp_json(&plugins);
    let clean_instr = top_level_instructions
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let fp_material = format!(
        "url={proxy_base_url}\nmcp={}\ninstr={}",
        serde_json::to_string(&mcp_json)?,
        clean_instr.unwrap_or("")
    );
    let fingerprint = kernel::sha256_hex(fp_material.as_bytes())[..12].to_string();
    let target_agent_dir = if clean_instr.is_none() && !has_enabled_mcp {
        paths.agent_dir.clone()
    } else {
        paths
            .data_dir
            .join("pi")
            .join("agent_profiles")
            .join(&fingerprint)
    };
    fs::create_dir_all(&target_agent_dir)?;

    let mut model_ids: BTreeSet<String> = BTreeSet::new();
    model_ids.insert(DEFAULT_MODEL_ID.to_string());
    if !config.default_model.trim().is_empty() {
        model_ids.insert(config.default_model.trim().to_string());
    }
    for &extra in extra_model_ids {
        let trimmed = extra.trim();
        if !trimmed.is_empty() {
            model_ids.insert(trimmed.to_string());
        }
    }

    let models_entries: Vec<Value> = model_ids
        .into_iter()
        .map(|id| {
            let mut obj = json!({
                "id": id,
                "name": id,
                "reasoning": true,
                "thinkingLevelMap": {
                    "minimal": "minimal",
                    "low": "low",
                    "medium": "medium",
                    "high": "high",
                    "xhigh": "xhigh",
                    "max": "max"
                },
                "input": ["text", "image"],
                "cost": {
                    "input": 0.0,
                    "output": 0.0,
                    "cacheRead": 0.0,
                    "cacheWrite": 0.0
                },
                "contextWindow": 200_000,
                "maxTokens": 16_384
            });
            if let Some(instr) = clean_instr {
                obj["samplingParams"] = json!({ "instructions": instr });
            }
            obj
        })
        .collect();

    let models_json = json!({
        "providers": {
            PI_PROVIDER_ID: {
                "name": "NOEXP Gateway Proxy",
                "baseUrl": proxy_base_url,
                "api": "openai-responses",
                "apiKey": "closure-managed",
                "compat": {
                    "supportsDeveloperRole": false,
                    "supportsStrictMode": false,
                    "supportsMaxOutputTokens": false,
                    "supportsLongCacheRetention": false,
                    "supportsExplicitPromptCacheMode": false
                },
                "models": models_entries
            }
        }
    });
    atomic_write_json(&target_agent_dir.join("models.json"), &models_json)?;

    let reserve_tokens = match config.compaction.reserve {
        kernel::CompactionReserve::Default => 30_000,
        kernel::CompactionReserve::Percent(p) => 2_000 * p,
        kernel::CompactionReserve::Tokens(t) => t,
    };
    let settings_json = json!({
        "defaultProvider": PI_PROVIDER_ID,
        "defaultModel": config.default_model,
        "defaultThinkingLevel": "off",
        "defaultProjectTrust": "never",
        "transport": "sse",
        "steeringMode": "all",
        "followUpMode": "all",
        "cacheWarming": "off",
        "quietStartup": true,
        "compaction": {
            "enabled": false,
            "reserveTokens": reserve_tokens,
            "keepRecentTokens": config.compaction.keep_recent_tokens
        },
        "branchSummary": {
            "skipPrompt": true
        },
        "retry": {
            "enabled": false,
            "maxRetries": 0,
            "provider": {
                "maxRetries": 0
            }
        }
    });
    atomic_write_json(&target_agent_dir.join("settings.json"), &settings_json)?;
    atomic_write_json(&target_agent_dir.join("mcp.json"), &mcp_json)?;

    Ok(SyncedAgentProfile {
        agent_dir: target_agent_dir,
        has_enabled_mcp,
        any_tampered,
    })
}

fn sanitize_mcp_server_name(raw: &str) -> String {
    let out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "plugin".to_string()
    } else {
        out
    }
}

fn canonicalize_mcp_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut missing_tail = Vec::new();
    let mut cursor = path;
    while let Some(parent) = cursor.parent() {
        if let Some(name) = cursor.file_name() {
            missing_tail.push(name.to_os_string());
        } else {
            break;
        }
        if let Ok(mut canon_parent) = fs::canonicalize(parent) {
            for comp in missing_tail.iter().rev() {
                canon_parent.push(comp);
            }
            return canon_parent;
        }
        cursor = parent;
    }
    path.to_path_buf()
}

/// Rejects MCP `args`/`entry_path` candidates targeting `<data_dir>` or any sensitive host credential directory.
pub(crate) fn is_allowed_mcp_host_file_path(
    candidate: &Path,
    data_dir: &Path,
    home: Option<&Path>,
) -> bool {
    let Some(home_dir) = home else {
        return false;
    };
    if !candidate.is_absolute() {
        return false;
    }
    let cand_canon = canonicalize_mcp_path(candidate);
    let data_canon = canonicalize_mcp_path(data_dir);
    if cand_canon.starts_with(&data_canon) || data_canon.starts_with(&cand_canon) {
        return false;
    }
    let policy = PiSandboxPolicy {
        data_dir: Some(data_canon),
        ..PiSandboxPolicy::default()
    };
    drivers::pi::is_allowed_pi_read_only_path(candidate, &policy, home_dir)
}

pub(crate) fn build_single_mcp_server_entry(manifest: &kernel::PluginManifest) -> Value {
    let cmd_trimmed = manifest.command.trim();
    if super::mcp::is_http_mcp_command(cmd_trimmed) {
        json!({
            "type": "streamable-http",
            "url": cmd_trimmed,
            "description": manifest.description,
            "exposure": "direct",
            "enabled": true
        })
    } else {
        let mut env_obj = serde_json::Map::new();
        for env_key in &manifest.env_allowlist {
            let k = env_key.trim();
            if !k.is_empty() && !drivers::pi::is_forbidden_pi_env_key(k) && std::env::var(k).is_ok()
            {
                env_obj.insert(k.to_string(), Value::String(format!("${{{k}}}")));
            }
        }
        json!({
            "type": "stdio",
            "command": cmd_trimmed,
            "args": manifest.args,
            "env": env_obj,
            "description": manifest.description,
            "exposure": "direct",
            "enabled": true
        })
    }
}

fn build_managed_mcp_json(plugins: &[PluginRecord]) -> (Value, bool) {
    let mut servers = serde_json::Map::new();
    let mut has_enabled = false;
    for rec in plugins {
        if rec.status != PluginStatus::Enabled {
            continue;
        }
        let server_name = kernel::sanitize_mcp_identifier(&rec.manifest.id);
        let entry = build_single_mcp_server_entry(&rec.manifest);
        servers.insert(server_name, entry);
        has_enabled = true;
    }
    (json!({ "mcpServers": servers }), has_enabled)
}

/// Materializes user skills into `<data_dir>/pi/skills/<id>/SKILL.md` for `--skill` loading.
pub fn write_managed_skills(paths: &PiRuntimePaths, skills: &[Skill]) -> AppResult<Vec<PathBuf>> {
    let mut out = Vec::with_capacity(skills.len());
    for skill in skills {
        let safe_id = sanitize_mcp_server_name(&skill.id);
        let dir = paths.skills_dir.join(&safe_id);
        fs::create_dir_all(&dir)?;
        let md_path = dir.join("SKILL.md");
        let desc = if skill.subtitle.trim().is_empty() {
            skill.title.trim()
        } else {
            skill.subtitle.trim()
        };
        let content = format!(
            "---\nname: {safe_id}\ndescription: {}\n---\n\n{}\n",
            desc.replace('\n', " "),
            skill.system_prompt.trim()
        );
        fs::write(&md_path, content)?;
        out.push(md_path);
    }
    Ok(out)
}

pub struct LaunchSpecParams<'a> {
    pub paths: &'a PiRuntimePaths,
    pub agent_dir_override: Option<PathBuf>,
    pub cwd: PathBuf,
    pub workspace_root: Option<PathBuf>,
    pub session: PiSessionTarget,
    pub mode: PermissionMode,
    pub model_id: &'a str,
    pub thinking_level: &'a str,
    pub tools: Vec<String>,
    pub exclude_tools: Vec<String>,
    pub system_prompt: Option<String>,
    pub append_system_prompts: Vec<String>,
    pub skills: Vec<PathBuf>,
    pub enable_builtin_mcp: bool,
    pub proxy_port: u16,
}

pub fn build_launch_spec(params: LaunchSpecParams<'_>) -> AppResult<PiLaunchSpec> {
    let bundled_extension = resolve_bundled_extension_path()?;
    let (explicit_binary, search_roots) = resolve_packaged_pi_override()?;
    let session_file = params.session.session_file().map(Path::to_path_buf);

    let mut read_only_paths = vec![params.paths.skills_dir.clone()];
    if let Some(ext_dir) = bundled_extension.parent() {
        read_only_paths.push(ext_dir.to_path_buf());
    } else {
        read_only_paths.push(bundled_extension.clone());
    }

    let mut spec = PiLaunchSpec::new(bundled_extension, params.cwd);
    spec.explicit_binary = explicit_binary;
    spec.search_roots = search_roots;
    spec.verification = PiBinaryVerification::EmbeddedManifest;
    spec.enable_builtin_mcp = params.enable_builtin_mcp;
    spec.session = params.session;
    let effective_agent_dir = params
        .agent_dir_override
        .unwrap_or_else(|| params.paths.agent_dir.clone());
    let mut extra_env = BTreeMap::new();
    if params.enable_builtin_mcp {
        if let Ok(raw_mcp) = fs::read_to_string(effective_agent_dir.join("mcp.json")) {
            if let Ok(parsed_mcp) = serde_json::from_str::<Value>(&raw_mcp) {
                if let Some(servers) = parsed_mcp.get("mcpServers").and_then(Value::as_object) {
                    for srv in servers.values() {
                        if let Some(args) = srv.get("args").and_then(Value::as_array) {
                            let home = kernel::home_dir();
                            for arg in args.iter().filter_map(Value::as_str) {
                                let p = Path::new(arg);
                                if p.is_absolute()
                                    && p.is_file()
                                    && is_allowed_mcp_host_file_path(
                                        p,
                                        &params.paths.data_dir,
                                        home.as_deref(),
                                    )
                                {
                                    read_only_paths.push(p.to_path_buf());
                                }
                            }
                        }
                        if let Some(env_map) = srv.get("env").and_then(Value::as_object) {
                            for key in env_map.keys() {
                                if !drivers::pi::is_forbidden_pi_env_key(key) {
                                    if let Ok(val) = std::env::var(key) {
                                        extra_env.insert(key.clone(), val);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    spec.agent_dir = Some(effective_agent_dir.clone());
    spec.skills = params.skills;
    spec.provider = Some(PI_PROVIDER_ID.to_string());
    spec.model = Some(params.model_id.to_string());
    spec.thinking_level = Some(params.thinking_level.to_string());
    spec.tools = params.tools;
    spec.exclude_tools = params.exclude_tools;
    spec.system_prompt = params.system_prompt;
    spec.append_system_prompts = params.append_system_prompts;
    spec.extra_env = extra_env;
    spec.sandbox = PiSandboxPolicy {
        workspace_root: params.workspace_root,
        data_dir: Some(params.paths.data_dir.clone()),
        default_data_dir: None,
        agent_dir: Some(effective_agent_dir),
        session_file,
        read_only_paths,
        read_only_workspace: params.mode == PermissionMode::Plan,
        loopback_proxy_port: Some(params.proxy_port),
        allow_outbound_network: params.mode != PermissionMode::Plan,
        allow_unsandboxed: false,
        hook_active: false,
    };
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    #[test]
    fn build_launch_spec_never_allows_unsandboxed_degradation() {
        let strategy = (
            prop_oneof![
                Just(PermissionMode::Plan),
                Just(PermissionMode::Collaborate),
                Just(PermissionMode::Yolo),
            ],
            any::<bool>(),
            any::<bool>(),
            1024_u16..=65535_u16,
        );
        let mut runner = TestRunner::new(Config::with_cases(32));
        runner
            .run(&strategy, |(mode, enable_mcp, has_ws, proxy_port)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let paths = PiRuntimePaths::from_data_dir(tmp.path());
                paths.ensure_dirs().expect("ensure dirs");
                let ws_dir = tmp.path().join("ws");
                fs::create_dir_all(&ws_dir).expect("ws dir");

                let spec = build_launch_spec(LaunchSpecParams {
                    paths: &paths,
                    agent_dir_override: None,
                    cwd: if has_ws {
                        ws_dir.clone()
                    } else {
                        paths.scratch_workspace_dir.clone()
                    },
                    workspace_root: has_ws.then_some(ws_dir),
                    session: PiSessionTarget::Ephemeral,
                    mode,
                    model_id: DEFAULT_MODEL_ID,
                    thinking_level: "off",
                    tools: Vec::new(),
                    exclude_tools: Vec::new(),
                    system_prompt: None,
                    append_system_prompts: Vec::new(),
                    skills: Vec::new(),
                    enable_builtin_mcp: enable_mcp,
                    proxy_port,
                })
                .expect("build_launch_spec");

                assert!(!spec.sandbox.allow_unsandboxed);
                assert_eq!(
                    spec.sandbox.read_only_workspace,
                    mode == PermissionMode::Plan
                );
                assert_eq!(
                    spec.sandbox.allow_outbound_network,
                    mode != PermissionMode::Plan
                );
                assert_eq!(spec.sandbox.loopback_proxy_port, Some(proxy_port));
                Ok(())
            })
            .expect("proptest");
    }
}
