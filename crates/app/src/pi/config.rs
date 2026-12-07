//! 职责：管理 `pi` 侧车目录布局、内置扩展/二进制定位、内容寻址受控 `--agent-dir/{models,settings,mcp}.json` 生成以及 `PiLaunchSpec` 组装。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `drivers::pi`、`store::SqliteStore` 与 `kernel`，绝不读取未信任工作区 `.pi/mcp.json`。
//! 核心不变量/约束：`defaultProjectTrust` 恒锁定 `"never"`；按模型集合与指令全量内容寻址隔离 `agent_profiles/<fp>`；`NOEXP_PI_BIN` 未设时强制校验打包侧车 SHA-256。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use drivers::pi::{
    current_pi_platform_key, embedded_pi_manifest, probe_pi_sandbox_availability,
    resolve_and_verify_pi_binary, PiBinaryVerification, PiLaunchSpec, PiSandboxPolicy,
    PiSessionTarget, VerifiedPiBinary,
};
use kernel::{
    format_mcp_tool_name, sanitize_mcp_identifier, AppError, AppResult, ErrorClass, GlobalConfig,
    PermissionMode, PluginRecord, PluginStatus, ReasoningEffort, SandboxAvailability, Skill,
};
use serde_json::{json, Value};
use store::SqliteStore;

pub const PI_PROVIDER_ID: &str = "noexp";
pub(crate) use super::profile_models::pi_provider_key;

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
        for dir in [
            &self.agent_dir,
            &self.sessions_dir,
            &self.skills_dir,
            &self.scratch_workspace_dir,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn conversation_session_path(&self, conversation_id: &str) -> PathBuf {
        let path = store::conversation_session_jsonl_path(&self.sessions_dir, conversation_id);
        ensure_parent(&path);
        path
    }

    pub fn group_bot_session_path(&self, conversation_id: &str, bot_id: &str) -> PathBuf {
        let path = store::group_bot_session_jsonl_path(&self.sessions_dir, conversation_id, bot_id);
        ensure_parent(&path);
        path
    }
}

fn ensure_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            tracing::warn!(path = %parent.display(), error = %err, "Failed to pre-create pi session dir");
        }
    }
}

fn compile_time_repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn resource_roots_with_installed(
    executable: Option<&Path>,
    app_dir: Option<&Path>,
    installed: &[&Path],
    source: &Path,
    cwd: Option<&Path>,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(exe_dir) = executable.and_then(Path::parent) {
        roots.push(exe_dir.to_path_buf());
        roots.push(exe_dir.join("resources"));
        if let Some(contents) = exe_dir.parent() {
            roots.push(contents.join("Resources"));
        }
    }
    if let Some(app_dir) = app_dir {
        roots.push(app_dir.join("usr/lib/noexp"));
        roots.push(app_dir.join("usr/lib/noexp-gray"));
    }
    for dir in installed {
        roots.push(dir.to_path_buf());
    }
    roots.push(source.to_path_buf());
    if let Some(cwd) = cwd {
        roots.push(cwd.to_path_buf());
    }
    roots
}

fn resource_roots(
    executable: Option<&Path>,
    app_dir: Option<&Path>,
    installed: &Path,
    source: &Path,
    cwd: Option<&Path>,
) -> Vec<PathBuf> {
    resource_roots_with_installed(executable, app_dir, &[installed], source, cwd)
}

pub(super) fn runtime_resource_roots() -> Vec<PathBuf> {
    resource_roots(
        std::env::current_exe().ok().as_deref(),
        std::env::var_os("APPDIR").map(PathBuf::from).as_deref(),
        Path::new("/usr/lib/noexp"),
        &compile_time_repo_root(),
        std::env::current_dir().ok().as_deref(),
    )
}

pub(super) fn pstack_resource_roots() -> Vec<PathBuf> {
    resource_roots_with_installed(
        std::env::current_exe().ok().as_deref(),
        std::env::var_os("APPDIR").map(PathBuf::from).as_deref(),
        &[
            Path::new("/usr/lib/noexp"),
            Path::new("/usr/lib/noexp-gray"),
        ],
        &compile_time_repo_root(),
        None,
    )
}

fn extension_in(roots: &[PathBuf]) -> AppResult<PathBuf> {
    roots
        .iter()
        .map(|root| root.join("sidecar/pi-extension/noexp.ts"))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            AppError::coded(
                "PI-020",
                ErrorClass::Bug,
                "Bundled first-party pi extension (sidecar/pi-extension/noexp.ts) not found",
            )
        })
}

pub fn resolve_bundled_extension_path() -> AppResult<PathBuf> {
    extension_in(&runtime_resource_roots())
}

fn packaged_pi_in(roots: &[PathBuf], platform: &str, binary: &str) -> Option<PathBuf> {
    let sidecar = if platform.starts_with("windows-") {
        "noexp-pi.exe"
    } else {
        "noexp-pi"
    };
    roots
        .iter()
        .flat_map(|root| {
            [
                root.join(sidecar),
                root.join("pi/package").join(binary),
                root.join("third_party/pi/dist")
                    .join(platform)
                    .join("package")
                    .join(binary),
            ]
        })
        .find(|p| p.is_file())
}

pub fn resolve_packaged_pi_override() -> AppResult<(Option<PathBuf>, Vec<PathBuf>)> {
    let search_roots = runtime_resource_roots();
    if kernel::env::PI_BIN.get().is_some() {
        return Ok((None, search_roots));
    }
    let Some(platform_key) = current_pi_platform_key() else {
        return Ok((None, search_roots));
    };
    let Some(asset) = embedded_pi_manifest().assets.get(platform_key) else {
        return Ok((None, search_roots));
    };
    Ok((
        packaged_pi_in(&search_roots, platform_key, &asset.binary),
        search_roots,
    ))
}

#[cfg(test)]
#[path = "resource_layout_tests.rs"]
mod resource_layout_tests;

pub fn verify_pi_sidecar_ready() -> AppResult<(VerifiedPiBinary, PathBuf, SandboxAvailability)> {
    let ext = resolve_bundled_extension_path()?;
    let (explicit, roots) = resolve_packaged_pi_override()?;
    let verified = resolve_and_verify_pi_binary(
        explicit.as_deref(),
        &roots,
        &PiBinaryVerification::EmbeddedManifest,
    )?;
    Ok((verified, ext, probe_pi_sandbox_availability()))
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

pub(super) fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> AppResult<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.{}.tmp",
        target.file_name().and_then(|s| s.to_str()).unwrap_or("cfg"),
        uuid::Uuid::new_v4().simple()
    ));
    if let Err(err) = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, target)) {
        let _removed = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

fn atomic_write_json(target: &Path, value: &Value) -> AppResult<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    if fs::read(target).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }
    atomic_write_bytes(target, &bytes)
}

pub struct SyncedAgentProfile {
    pub agent_dir: PathBuf,
    pub has_enabled_mcp: bool,
    pub any_tampered: bool,
    pub enabled_mcp_tools: Vec<String>,
}

pub fn sync_managed_agent_dir(
    paths: &PiRuntimePaths,
    store: &SqliteStore,
    config: &GlobalConfig,
    proxy_base_url: &str,
    extra_model_ids: &[&str],
) -> AppResult<SyncedAgentProfile> {
    sync_managed_agent_profile(paths, store, config, proxy_base_url, extra_model_ids, None)
}

/// Writes a content-addressed managed agent profile directory isolating `models.json`, `settings.json`,
/// and `mcp.json` across concurrent runs with distinct models, plugins, or top-level instructions.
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
    let (mcp_json, has_enabled_mcp, enabled_mcp_tools) = build_managed_mcp_json(&plugins);
    let clean_instr = top_level_instructions
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let profile_models = super::profile_models::build_profile_models(
        store,
        config,
        proxy_base_url,
        extra_model_ids,
        clean_instr,
    )?;
    let reserve_tokens = match config.compaction.reserve {
        kernel::CompactionReserve::Default => 30_000,
        kernel::CompactionReserve::Percent(p) => 2_000 * p,
        kernel::CompactionReserve::Tokens(t) => t,
    };
    let fp_material = format!(
        "v181\nurl={proxy_base_url}\n{}\nreserve={reserve_tokens}:{}\nmcp={}\ninstr={}",
        profile_models.fingerprint,
        config.compaction.keep_recent_tokens,
        serde_json::to_string(&mcp_json)?,
        clean_instr.unwrap_or("")
    );
    let fingerprint = kernel::sha256_hex(fp_material.as_bytes())[..16].to_string();
    let target_agent_dir = paths
        .data_dir
        .join("pi")
        .join("agent_profiles")
        .join(&fingerprint);
    fs::create_dir_all(&target_agent_dir)?;

    let settings_json = json!({
        "defaultProvider": profile_models.default_provider,
        "defaultModel": profile_models.default_model,
        "defaultThinkingLevel": "off",
        "defaultProjectTrust": "never",
        "defaultTools": ["+grep", "+find", "+ls", "+codemode", "+tool_search"],
        "enableSkillCommands": true,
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
        "branchSummary": { "skipPrompt": true },
        "retry": { "enabled": false, "maxRetries": 0, "provider": { "maxRetries": 0 } }
    });
    atomic_write_json(
        &target_agent_dir.join("models.json"),
        &profile_models.models_json,
    )?;
    atomic_write_json(&target_agent_dir.join("settings.json"), &settings_json)?;
    atomic_write_json(&target_agent_dir.join("mcp.json"), &mcp_json)?;

    Ok(SyncedAgentProfile {
        agent_dir: target_agent_dir,
        has_enabled_mcp,
        any_tampered,
        enabled_mcp_tools,
    })
}

fn canonicalize_mcp_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut missing_tail = Vec::new();
    let mut cursor = path;
    while let Some(parent) = cursor.parent() {
        let Some(name) = cursor.file_name() else {
            break;
        };
        missing_tail.push(name.to_os_string());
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
    let home_canon = canonicalize_mcp_path(home_dir);
    if drivers::pi::is_under_denied_prefix(candidate, &data_canon)
        || drivers::pi::is_under_denied_prefix(&cand_canon, &data_canon)
        || drivers::pi::is_under_denied_prefix(&data_canon, &cand_canon)
    {
        return false;
    }
    for denied_rel in [
        ".ssh",
        ".aws",
        ".gnupg",
        ".kube",
        ".docker",
        ".config/gcloud",
        ".config/gh",
        ".git-credentials",
        ".netrc",
        ".npmrc",
        ".pypirc",
        "Library/Keychains",
        "Library/Application Support/noexp",
        ".local/share/noexp",
        "AppData/Roaming/noexp",
        "AppData/Local/noexp",
    ] {
        if drivers::pi::is_under_denied_prefix(&cand_canon, &home_canon.join(denied_rel)) {
            return false;
        }
    }
    let policy = PiSandboxPolicy {
        data_dir: Some(data_canon),
        ..PiSandboxPolicy::default()
    };
    drivers::pi::is_allowed_pi_read_only_path(&cand_canon, &policy, &home_canon)
}

pub(crate) fn build_single_mcp_server_entry(manifest: &kernel::PluginManifest) -> Value {
    let cmd_trimmed = manifest.command.trim();
    if super::mcp::is_http_mcp_command(cmd_trimmed) {
        json!({
            "type": "streamable-http",
            "url": cmd_trimmed,
            // Managed manifests currently expose anonymous HTTP only. An explicit empty
            // Authorization header disables pi's implicit OAuth credential-store access.
            "headers": { "Authorization": "" },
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

fn build_managed_mcp_json(plugins: &[PluginRecord]) -> (Value, bool, Vec<String>) {
    let mut servers = serde_json::Map::new();
    let mut enabled_tools = Vec::new();
    let mut has_enabled = false;
    for rec in plugins {
        if rec.status != PluginStatus::Enabled {
            continue;
        }
        servers.insert(
            sanitize_mcp_identifier(&rec.manifest.id),
            build_single_mcp_server_entry(&rec.manifest),
        );
        for t in &rec.tools {
            enabled_tools.push(format_mcp_tool_name(&rec.manifest.id, &t.name));
        }
        has_enabled = true;
    }
    (
        json!({
            "$schema": "https://pi.dev/schemas/mcp.schema.json",
            "mcpServers": servers
        }),
        has_enabled,
        enabled_tools,
    )
}

pub fn write_managed_skills(paths: &PiRuntimePaths, skills: &[Skill]) -> AppResult<Vec<PathBuf>> {
    let mut out = Vec::with_capacity(skills.len());
    for skill in skills {
        let safe_id = super::system_skills::sanitize_skill_name(&skill.id);
        let dir = paths.skills_dir.join(&safe_id);
        fs::create_dir_all(&dir)?;
        let md_path = dir.join("SKILL.md");
        let desc = if skill.subtitle.trim().is_empty() {
            skill.title.trim()
        } else {
            skill.subtitle.trim()
        };
        let desc_single_line = desc.split_whitespace().collect::<Vec<_>>().join(" ");
        let desc_yaml = serde_json::to_string(if desc_single_line.is_empty() {
            safe_id.as_str()
        } else {
            desc_single_line.as_str()
        })?;
        let content = format!(
            "---\nname: {safe_id}\ndescription: {desc_yaml}\n---\n\n{}\n",
            skill.system_prompt.trim()
        );
        if !fs::read(&md_path).is_ok_and(|existing| existing == content.as_bytes()) {
            fs::write(&md_path, content.as_bytes())?;
        }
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
    pub provider: &'a str,
    pub model_id: &'a str,
    pub thinking_level: &'a str,
    pub tools: Vec<String>,
    pub exclude_tools: Vec<String>,
    pub system_prompt: Option<String>,
    pub append_system_prompts: Vec<String>,
    pub skills: Vec<PathBuf>,
    pub extra_read_only_paths: Vec<PathBuf>,
    pub enable_builtin_mcp: bool,
    pub proxy_port: Option<u16>,
    pub proxy_uds_path: Option<PathBuf>,
}

pub fn build_launch_spec(params: LaunchSpecParams<'_>) -> AppResult<PiLaunchSpec> {
    let bundled_extension = resolve_bundled_extension_path()?;
    let (explicit_binary, search_roots) = resolve_packaged_pi_override()?;
    let session_file = params.session.session_file().map(Path::to_path_buf);

    let mut read_only_paths = vec![params.paths.skills_dir.clone()];
    read_only_paths.push(
        bundled_extension
            .parent()
            .map_or_else(|| bundled_extension.clone(), Path::to_path_buf),
    );
    for ro in params.extra_read_only_paths {
        if !read_only_paths.contains(&ro) {
            read_only_paths.push(ro);
        }
    }
    for skill_entry in &params.skills {
        let dir_opt = if skill_entry.is_dir() {
            Some(skill_entry.as_path())
        } else {
            skill_entry.parent()
        };
        if let Some(dir) = dir_opt {
            let dir_buf = dir.to_path_buf();
            let covered = read_only_paths
                .iter()
                .any(|existing| existing.is_dir() && dir_buf.starts_with(existing));
            if !covered && !read_only_paths.contains(&dir_buf) {
                read_only_paths.push(dir_buf);
            }
        }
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
                    let home = kernel::home_dir();
                    for srv in servers.values() {
                        if let Some(args) = srv.get("args").and_then(Value::as_array) {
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
    spec.provider = Some(params.provider.to_string());
    spec.model = Some(params.model_id.to_string());
    spec.thinking_level = Some(params.thinking_level.to_string());
    spec.tools = if params.tools.is_empty() {
        vec![
            "+grep".to_string(),
            "+find".to_string(),
            "+ls".to_string(),
            "+codemode".to_string(),
            "+tool_search".to_string(),
        ]
    } else {
        params.tools
    };
    spec.exclude_tools = params.exclude_tools;
    spec.system_prompt = params.system_prompt;
    spec.append_system_prompts = params.append_system_prompts;
    spec.extra_env = extra_env;
    let allow_outbound_network = params.mode != PermissionMode::Plan;
    let proxy_uds_path = if !allow_outbound_network && params.proxy_port.is_some() {
        params.proxy_uds_path
    } else {
        None
    };
    spec.sandbox = PiSandboxPolicy {
        workspace_root: params.workspace_root,
        data_dir: Some(params.paths.data_dir.clone()),
        default_data_dir: None,
        agent_dir: Some(effective_agent_dir),
        session_file,
        read_only_paths,
        read_only_workspace: params.mode == PermissionMode::Plan,
        loopback_proxy_port: params.proxy_port,
        proxy_uds_path,
        allow_outbound_network,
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
                let paths = PiRuntimePaths::from_data_dir(&tmp.path().join("data"));
                paths.ensure_dirs().expect("ensure dirs");
                let ws_dir = tmp.path().join("ws");
                fs::create_dir_all(&ws_dir).expect("ws dir");

                let uds_sock = tmp.path().join("proxy.sock");
                fs::write(&uds_sock, b"").expect("uds sock stub");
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
                    provider: PI_PROVIDER_ID,
                    model_id: kernel::DEFAULT_MODEL_ID,
                    thinking_level: "off",
                    tools: Vec::new(),
                    exclude_tools: Vec::new(),
                    system_prompt: None,
                    append_system_prompts: Vec::new(),
                    skills: Vec::new(),
                    extra_read_only_paths: Vec::new(),
                    enable_builtin_mcp: enable_mcp,
                    proxy_port: Some(proxy_port),
                    proxy_uds_path: Some(uds_sock.clone()),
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
                assert_eq!(
                    spec.sandbox.proxy_uds_path,
                    (mode == PermissionMode::Plan).then_some(uds_sock)
                );

                // Linux bwrap must build cleanly in ALL modes (including Plan & read-only delegates)!
                let run_tmp = tmp.path().join("run_tmp");
                let home = tmp.path().join("home");
                let pi_bin = tmp.path().join("pi-bin");
                fs::create_dir_all(&run_tmp).expect("run_tmp");
                fs::create_dir_all(&home).expect("home");
                fs::write(&pi_bin, b"bin").expect("pi_bin");
                let bwrap = drivers::pi::build_pi_linux_bwrap_args(
                    &spec.sandbox,
                    &run_tmp,
                    &home,
                    &pi_bin,
                    &["--mode".into(), "rpc".into()],
                )
                .expect("linux bwrap args must succeed for Plan, Collaborate, and Yolo");
                assert_eq!(
                    bwrap.iter().any(|a| a == "--unshare-net"),
                    mode == PermissionMode::Plan
                );
                Ok(())
            })
            .expect("proptest");
    }

    fn flip_case(s: &str, mask: u32) -> String {
        s.chars()
            .enumerate()
            .map(|(i, ch)| {
                if (mask >> (i % 31)) & 1 == 1 {
                    ch.to_ascii_uppercase()
                } else {
                    ch
                }
            })
            .collect()
    }

    #[test]
    fn mcp_host_file_path_rejects_case_variants_and_dotdot_components() {
        let data = Path::new("/Users/tester/Library/Application Support/noexp");
        let home = Path::new("/Users/tester");
        let mut runner = TestRunner::new(Config::with_cases(64));
        let strategy = (
            prop_oneof![
                Just(".ssh"),
                Just(".aws"),
                Just(".gnupg"),
                Just(".kube"),
                Just(".config/gcloud"),
                Just("Library/Keychains"),
            ],
            any::<u32>(),
            "[a-zA-Z0-9_-]{1,12}",
        );
        runner
            .run(&strategy, |(sensitive, mask, leaf)| {
                let mutated_home = PathBuf::from(flip_case("/Users/tester", mask))
                    .join(flip_case(sensitive, mask.rotate_left(7)))
                    .join(&leaf);
                assert!(
                    !is_allowed_mcp_host_file_path(&mutated_home, data, Some(home)),
                    "must reject sensitive home path {mutated_home:?}"
                );
                let mutated_data = PathBuf::from(flip_case(
                    "/Users/tester/Library/Application Support/noexp",
                    mask,
                ))
                .join("secrets")
                .join(&leaf);
                assert!(
                    !is_allowed_mcp_host_file_path(&mutated_data, data, Some(home)),
                    "must reject data_dir path {mutated_data:?}"
                );
                let traversal = PathBuf::from("/opt/mcp/plugins/../secrets").join(&leaf);
                assert!(!is_allowed_mcp_host_file_path(&traversal, data, Some(home)));
                let safe = PathBuf::from("/opt/mcp/plugins").join(&leaf);
                assert!(is_allowed_mcp_host_file_path(&safe, data, Some(home)));
                Ok(())
            })
            .expect("proptest mcp host path");
        assert!(!is_allowed_mcp_host_file_path(
            Path::new("relative/server.js"),
            data,
            Some(home)
        ));
    }

    #[test]
    fn build_launch_spec_uses_noexp_p_provider_and_upstream_model() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = PiRuntimePaths::from_data_dir(&tmp.path().join("data"));
        let spec = build_launch_spec(LaunchSpecParams {
            paths: &paths,
            agent_dir_override: None,
            cwd: paths.scratch_workspace_dir.clone(),
            workspace_root: None,
            session: PiSessionTarget::Ephemeral,
            mode: PermissionMode::Yolo,
            provider: "noexp-p-deepseek",
            model_id: "deepseek-chat",
            thinking_level: "off",
            tools: Vec::new(),
            exclude_tools: Vec::new(),
            system_prompt: None,
            append_system_prompts: Vec::new(),
            skills: Vec::new(),
            extra_read_only_paths: Vec::new(),
            enable_builtin_mcp: false,
            proxy_port: None,
            proxy_uds_path: None,
        })
        .expect("launch spec");
        assert_eq!(spec.provider.as_deref(), Some("noexp-p-deepseek"));
        assert_eq!(spec.model.as_deref(), Some("deepseek-chat"));
    }

    #[test]
    fn managed_profile_writes_provider_grouped_models_json() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = PiRuntimePaths::from_data_dir(&tmp.path().join("data"));
        let store = SqliteStore::open_in_memory().expect("store");
        let provider = kernel::ModelProviderConfig {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
            api_kind: kernel::ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: String::new(),
            has_api_key: false,
        };
        crate::pi::credentials::seed_provider_for_tests(&store, &provider).expect("provider");
        store
            .save_provider_catalog_cache(
                "deepseek",
                &[kernel::ModelSpec {
                    id: "deepseek/deepseek-chat".into(),
                    name: "deepseek-chat".into(),
                    provider: "DeepSeek".into(),
                    provider_id: "deepseek".into(),
                    context_window: Some(128_000),
                    kind: kernel::ModelKind::Chat,
                    is_estimated: false,
                    supported_efforts: Vec::new(),
                    default_effort: None,
                    unsupported_efforts: Vec::new(),
                }],
            )
            .expect("catalog");
        let mut config = GlobalConfig::default();
        config.providers = vec![provider];
        config.default_model = "deepseek/deepseek-chat".into();
        let profile = sync_managed_agent_profile(
            &paths,
            &store,
            &config,
            "http://127.0.0.1:4242/v1",
            &["deepseek/deepseek-chat"],
            None,
        )
        .expect("profile");
        let raw = fs::read_to_string(profile.agent_dir.join("models.json")).expect("models.json");
        let models: Value = serde_json::from_str(&raw).expect("models json");
        assert!(models["providers"].get("deepseek").is_none());
        let deepseek = &models["providers"]["noexp-p-deepseek"];
        assert_eq!(deepseek["api"], "openai-responses");
        assert_eq!(deepseek["apiKey"], "closure-managed");
        assert_eq!(deepseek["baseUrl"], "http://127.0.0.1:4242/v1");
        assert_eq!(deepseek["models"][0]["id"], "deepseek-chat");
        let settings: Value = serde_json::from_str(
            &fs::read_to_string(profile.agent_dir.join("settings.json")).expect("settings"),
        )
        .expect("settings json");
        assert_eq!(settings["defaultProvider"], "noexp-p-deepseek");
        assert_eq!(settings["defaultModel"], "deepseek-chat");
    }
}
