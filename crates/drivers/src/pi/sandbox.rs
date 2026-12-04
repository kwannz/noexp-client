//! 职责：实现 `drivers::pi` 唯一的子进程派生入口 `spawn_confined`（受 `pnpm check` 规则 2 强制约束），组装安全启动参数、环境白名单与 OS 沙箱。
//! 边界与依赖：位于 `crates/drivers/src/pi`，复用 `crate::terminal::sandbox` 的 macOS SBPL 辅助函数与 `crate::process::spawn`。
//! 核心不变量/约束：派生前强制通过 `resolve_and_verify_pi_binary` 校验 SHA-256；`env_clear()` 后严禁注入任何网关密钥或代理令牌；OS 沙箱阻断读取 `.noexp_secret`、`.noexp_palace_*.secret`、`~/.ssh` 与兄弟构建数据目录。

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use kernel::{AppResult, SandboxAvailability};

use super::error::PiError;
use super::manifest::{resolve_and_verify_pi_binary, PiBinaryVerification, VerifiedPiBinary};
use crate::process::{self, ManagedChild, ProcessSpec};
use crate::terminal::sandbox::{
    canonicalize_best_effort, collect_ancestor_metadata_dirs, collect_sensitive_host_read_dirs,
    escape_sbpl_str, resolve_sandbox_exec_binary,
};

#[cfg(target_os = "linux")]
const LINUX_BWRAP_BIN: &str = "/usr/bin/bwrap";

/// RAII temporary directory created per confined `pi` process and deleted on drop.
pub struct PiTempDirGuard {
    path: PathBuf,
}

impl PiTempDirGuard {
    fn create() -> Result<Self, PiError> {
        let dir = std::env::temp_dir().join(format!("noexp-pi-tmp-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).map_err(|err| PiError::SandboxUnavailable {
            detail: format!(
                "failed to create confined pi temp dir '{}': {err}",
                dir.display()
            ),
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(err) = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)) {
                tracing::warn!(
                    module = "PI",
                    path = %dir.display(),
                    error = %err,
                    "Failed to tighten confined pi temp dir permissions to 0700"
                );
            }
        }
        Ok(Self { path: dir })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PiTempDirGuard {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    module = "PI",
                    path = %self.path.display(),
                    error = %err,
                    "Failed to remove confined pi temp dir"
                );
            }
        }
    }
}

/// Session persistence target passed to `pi --mode rpc`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PiSessionTarget {
    #[default]
    Ephemeral,
    Persistent {
        session_file: PathBuf,
        session_dir: Option<PathBuf>,
    },
}

impl PiSessionTarget {
    pub fn session_file(&self) -> Option<&Path> {
        match self {
            Self::Ephemeral => None,
            Self::Persistent { session_file, .. } => Some(session_file.as_path()),
        }
    }
}

/// OS confinement policy enforced when spawning `pi`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PiSandboxPolicy {
    pub workspace_root: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub default_data_dir: Option<PathBuf>,
    pub agent_dir: Option<PathBuf>,
    pub session_file: Option<PathBuf>,
    pub read_only_paths: Vec<PathBuf>,
    pub read_only_workspace: bool,
    pub loopback_proxy_port: Option<u16>,
    pub allow_outbound_network: bool,
    pub allow_unsandboxed: bool,
    pub hook_active: bool,
}

/// Complete launch specification for one confined `pi --mode rpc` subprocess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiLaunchSpec {
    pub explicit_binary: Option<PathBuf>,
    pub search_roots: Vec<PathBuf>,
    pub verification: PiBinaryVerification,
    pub bundled_extension: PathBuf,
    pub enable_builtin_mcp: bool,
    pub cwd: PathBuf,
    pub session: PiSessionTarget,
    pub agent_dir: Option<PathBuf>,
    pub skills: Vec<PathBuf>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub tools: Vec<String>,
    pub exclude_tools: Vec<String>,
    pub system_prompt: Option<String>,
    pub append_system_prompts: Vec<String>,
    pub extra_env: BTreeMap<String, String>,
    pub sandbox: PiSandboxPolicy,
}

impl PiLaunchSpec {
    pub fn new(bundled_extension: PathBuf, cwd: PathBuf) -> Self {
        Self {
            explicit_binary: None,
            search_roots: Vec::new(),
            verification: PiBinaryVerification::EmbeddedManifest,
            bundled_extension,
            enable_builtin_mcp: false,
            cwd,
            session: PiSessionTarget::Ephemeral,
            agent_dir: None,
            skills: Vec::new(),
            provider: None,
            model: None,
            thinking_level: None,
            tools: Vec::new(),
            exclude_tools: Vec::new(),
            system_prompt: None,
            append_system_prompts: Vec::new(),
            extra_env: BTreeMap::new(),
            sandbox: PiSandboxPolicy::default(),
        }
    }
}

/// Spawned confined `pi` process paired with its verified binary metadata and RAII temp dir.
pub struct ConfinedPiSpawn {
    pub(crate) child: ManagedChild,
    pub verified_binary: VerifiedPiBinary,
    pub sandboxed: bool,
    pub argv: Vec<String>,
    _temp_dir_guard: PiTempDirGuard,
}

/// Reports whether OS-level confinement is available for `pi` on this host.
// integration-test-hook: crates/drivers/tests/pi_sandbox_tests.rs checks host confinement availability.
pub fn probe_pi_sandbox_availability() -> SandboxAvailability {
    #[cfg(target_os = "macos")]
    {
        match resolve_sandbox_exec_binary() {
            Ok(_) => SandboxAvailability::Available,
            Err(reason) => SandboxAvailability::Unavailable { reason },
        }
    }
    #[cfg(target_os = "linux")]
    {
        if Path::new(LINUX_BWRAP_BIN).is_file() {
            SandboxAvailability::Available
        } else {
            SandboxAvailability::Unavailable {
                reason: format!("bubblewrap binary not found at {LINUX_BWRAP_BIN}"),
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        SandboxAvailability::Unavailable {
            reason: format!(
                "filesystem sandbox requires macOS Seatbelt or Linux bubblewrap (host: {})",
                std::env::consts::OS
            ),
        }
    }
}

const fn safe_host_env_keys(is_windows: bool) -> &'static [&'static str] {
    if is_windows {
        &[
            "PATH",
            "HOME",
            "USERPROFILE",
            "SYSTEMROOT",
            "SYSTEMDRIVE",
            "COMSPEC",
            "PATHEXT",
            "APPDATA",
            "LOCALAPPDATA",
            "WINDIR",
        ]
    } else {
        &[
            "PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "USER", "LOGNAME", "SHELL",
        ]
    }
}

/// Rejects any environment variable key that could carry credentials, tokens, or internal `NOEXP_*` state.
pub fn is_forbidden_pi_env_key(key: &str) -> bool {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return true;
    }
    let upper = trimmed.to_ascii_uppercase();
    // Derive the `NOEXP_` prefix from the registry entry so Rule 19 remains literal-clean.
    let app_prefix = kernel::env::PI_BIN
        .name
        .split_inclusive('_')
        .next()
        .unwrap_or("NOEXP");
    if upper.starts_with(app_prefix) {
        return true;
    }
    const FORBIDDEN_SUBSTRINGS: &[&str] = &[
        "API_KEY",
        "APIKEY",
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "BEARER",
        "AUTHORIZATION",
        "PRIVATE_KEY",
        "OPENAI_",
        "ANTHROPIC_",
        "GEMINI_",
        "GOOGLE_API",
        "AZURE_OPENAI",
        "AWS_SECRET",
        "AWS_SESSION",
        "GITHUB_",
        "GH_TOKEN",
        "SSH_AUTH_SOCK",
    ];
    FORBIDDEN_SUBSTRINGS
        .iter()
        .any(|needle| upper.contains(needle))
}

/// Builds the clean `env_clear()` allowlist for `pi`, failing closed if `extra_env` contains secret-like keys.
pub fn build_pi_env(
    spec: &PiLaunchSpec,
    verified_binary: &VerifiedPiBinary,
    run_temp_dir: &Path,
) -> Result<Vec<(OsString, OsString)>, PiError> {
    for key in spec.extra_env.keys() {
        if is_forbidden_pi_env_key(key) {
            return Err(PiError::SandboxUnavailable {
                detail: format!(
                    "refused to pass forbidden credential or internal env key '{key}' to pi"
                ),
            });
        }
    }

    let mut env_map: BTreeMap<String, OsString> = BTreeMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    for &key in safe_host_env_keys(cfg!(windows)) {
        if seen.insert(key.to_string()) {
            if let Some(val) = std::env::var_os(key) {
                env_map.insert(key.to_string(), val);
            }
        }
    }

    for (key, value) in &spec.extra_env {
        env_map.insert(key.trim().to_string(), OsString::from(value));
    }

    let tmp_os = run_temp_dir.as_os_str().to_os_string();
    env_map.insert("TMPDIR".to_string(), tmp_os.clone());
    if cfg!(windows) {
        env_map.insert("TEMP".to_string(), tmp_os.clone());
        env_map.insert("TMP".to_string(), tmp_os);
    }
    env_map.insert("PI_OFFLINE".to_string(), OsString::from("1"));
    env_map.insert("PI_SKIP_VERSION_CHECK".to_string(), OsString::from("1"));
    env_map.insert(
        "NO_PROXY".to_string(),
        OsString::from("127.0.0.1,localhost,::1"),
    );
    env_map.insert(
        "no_proxy".to_string(),
        OsString::from("127.0.0.1,localhost,::1"),
    );
    if let Some(ref pkg_dir) = verified_binary.package_dir {
        env_map.insert(
            "PI_PACKAGE_DIR".to_string(),
            pkg_dir.as_os_str().to_os_string(),
        );
    }
    if spec.sandbox.hook_active {
        env_map.insert(
            kernel::env::HOOK_ACTIVE.name.to_string(),
            OsString::from("1"),
        );
    }

    Ok(env_map
        .into_iter()
        .map(|(k, v)| (OsString::from(k), v))
        .collect())
}

/// Builds the mandatory confined CLI argument vector for `pi`.
pub fn build_pi_cli_args(spec: &PiLaunchSpec) -> Result<Vec<String>, PiError> {
    if !spec.bundled_extension.is_file() {
        return Err(PiError::SandboxUnavailable {
            detail: format!(
                "bundled pi extension does not exist: '{}'",
                spec.bundled_extension.display()
            ),
        });
    }
    let ext_canon = canonicalize_best_effort(&spec.bundled_extension);
    let mut args = vec![
        "--mode".to_string(),
        "rpc".to_string(),
        "--offline".to_string(),
        "--no-approve".to_string(),
        "--no-extensions".to_string(),
        "--no-skills".to_string(),
        "--no-prompt-templates".to_string(),
        "--no-context-files".to_string(),
        "-e".to_string(),
        ext_canon.to_string_lossy().into_owned(),
    ];
    if spec.enable_builtin_mcp {
        args.push("-e".to_string());
        args.push("builtin:mcp".to_string());
    } else {
        args.push("--no-mcp".to_string());
    }

    if let Some(ref agent_dir) = spec.agent_dir {
        let dir_canon = canonicalize_best_effort(agent_dir);
        args.push("--agent-dir".to_string());
        args.push(dir_canon.to_string_lossy().into_owned());
    }

    match &spec.session {
        PiSessionTarget::Ephemeral => {
            args.push("--no-session".to_string());
        }
        PiSessionTarget::Persistent {
            session_file,
            session_dir,
        } => {
            if let Some(dir) = session_dir {
                let dir_canon = canonicalize_best_effort(dir);
                args.push("--session-dir".to_string());
                args.push(dir_canon.to_string_lossy().into_owned());
            }
            let file_canon = canonicalize_best_effort(session_file);
            args.push("--session".to_string());
            args.push(file_canon.to_string_lossy().into_owned());
        }
    }

    for skill_path in &spec.skills {
        let canon = canonicalize_best_effort(skill_path);
        args.push("--skill".to_string());
        args.push(canon.to_string_lossy().into_owned());
    }
    if let Some(ref provider) = spec.provider {
        args.push("--provider".to_string());
        args.push(provider.clone());
    }
    if let Some(ref model) = spec.model {
        args.push("--model".to_string());
        args.push(model.clone());
    }
    if let Some(ref thinking) = spec.thinking_level {
        args.push("--thinking".to_string());
        args.push(thinking.clone());
    }
    if !spec.tools.is_empty() {
        args.push("--tools".to_string());
        args.push(spec.tools.join(","));
    }
    if !spec.exclude_tools.is_empty() {
        args.push("--exclude-tools".to_string());
        args.push(spec.exclude_tools.join(","));
    }
    if let Some(ref system_prompt) = spec.system_prompt {
        args.push("--system-prompt".to_string());
        args.push(system_prompt.clone());
    }
    for prompt_extra in &spec.append_system_prompts {
        args.push("--append-system-prompt".to_string());
        args.push(prompt_extra.clone());
    }

    Ok(args)
}

fn sbpl_escape(path: &Path) -> Result<String, PiError> {
    escape_sbpl_str(path).map_err(|msg| PiError::SandboxUnavailable {
        detail: format!("{msg}: '{}'", path.display()),
    })
}

fn push_reallowed_subpath(
    lines: &mut Vec<String>,
    target: &Path,
    denied_dirs: &[PathBuf],
    writable: bool,
) -> Result<(), PiError> {
    let canon = canonicalize_best_effort(target);
    for ancestor in collect_ancestor_metadata_dirs(&canon, denied_dirs) {
        let escaped = sbpl_escape(&ancestor)?;
        lines.push(format!(
            "(allow file-read-metadata (literal \"{escaped}\"))"
        ));
    }
    let escaped = sbpl_escape(&canon)?;
    lines.push(format!("(allow file-read* (subpath \"{escaped}\"))"));
    if writable {
        lines.push(format!("(allow file-write* (subpath \"{escaped}\"))"));
    }
    Ok(())
}

fn is_protected_secret_or_db_filename(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name == ".noexp_secret"
        || (name.starts_with(".noexp_palace_") && name.ends_with(".secret"))
        || name == "noexp_workspace.db"
        || name.starts_with("noexp_workspace.db-")
        || name.starts_with("noexp_workspace.db.")
        || name.starts_with("noexp_workspace.db_")
        || name == "app.db"
        || name.starts_with("app.db-")
        || name.starts_with("app.db.")
        || name.starts_with("app.db_")
}

/// Collects all host credential and app-state directories denied for `pi` reads/writes.
pub fn collect_pi_denied_read_dirs(
    workspace_canon: Option<&Path>,
    data_dir: Option<&Path>,
    default_data_dir: Option<&Path>,
    home: &Path,
) -> Vec<PathBuf> {
    let home_canon = canonicalize_best_effort(home);
    let mut denied =
        collect_sensitive_host_read_dirs(workspace_canon, data_dir, default_data_dir, &home_canon);
    denied.extend([
        home_canon.join(".aws"),
        home_canon.join(".gnupg"),
        home_canon.join(".kube"),
        home_canon.join(".docker"),
        home_canon.join(".config").join("gcloud"),
    ]);
    for id in kernel::BUILD_APP_IDENTIFIERS {
        denied.push(home_canon.join(".local").join("share").join(id));
        denied.push(home_canon.join(".config").join(id));
    }
    denied.sort();
    denied.dedup();
    denied
}

/// Returns `true` iff `candidate` may be re-exposed via `PiSandboxPolicy::read_only_paths`
/// without punching through any host credential or `<data_dir>` confinement boundary.
pub fn is_allowed_pi_read_only_path(
    candidate: &Path,
    policy: &PiSandboxPolicy,
    home: &Path,
) -> bool {
    if !candidate.is_absolute() || is_protected_secret_or_db_filename(candidate) {
        return false;
    }
    let canon = canonicalize_best_effort(candidate);
    if is_protected_secret_or_db_filename(&canon) {
        return false;
    }
    let ws_canon = policy
        .workspace_root
        .as_deref()
        .map(canonicalize_best_effort);
    let denied_dirs = collect_pi_denied_read_dirs(
        ws_canon.as_deref(),
        policy.data_dir.as_deref(),
        policy.default_data_dir.as_deref(),
        home,
    );
    let data_dir_canon = policy.data_dir.as_deref().map(canonicalize_best_effort);
    let skills_root = data_dir_canon
        .as_ref()
        .map(|dd| dd.join("pi").join("skills"));
    let ext_root = data_dir_canon
        .as_ref()
        .map(|dd| dd.join("pi").join("extension"));

    for denied in &denied_dirs {
        if denied.starts_with(&canon) {
            return false;
        }
        if canon.starts_with(denied) {
            let in_managed_ro_subdir = skills_root
                .as_deref()
                .is_some_and(|sr| canon.starts_with(sr))
                || ext_root.as_deref().is_some_and(|er| canon.starts_with(er));
            let allowed_managed =
                data_dir_canon.as_deref() == Some(denied.as_path()) && in_managed_ro_subdir;
            if !allowed_managed {
                return false;
            }
        }
    }
    true
}

/// Builds the macOS Seatbelt (`sandbox-exec -p`) profile confining `pi`.
pub fn build_pi_macos_sandbox_profile(
    policy: &PiSandboxPolicy,
    run_temp_dir: &Path,
) -> Result<String, PiError> {
    let home = kernel::home_dir().ok_or_else(|| PiError::SandboxUnavailable {
        detail: "neither HOME nor USERPROFILE names a directory; cannot confine ~/.ssh or app data"
            .to_string(),
    })?;
    let workspace_canon = policy
        .workspace_root
        .as_deref()
        .map(canonicalize_best_effort);
    let denied_dirs = collect_pi_denied_read_dirs(
        workspace_canon.as_deref(),
        policy.data_dir.as_deref(),
        policy.default_data_dir.as_deref(),
        &home,
    );

    let mut lines = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        "(deny file-write*)".to_string(),
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\"))".to_string(),
    ];

    let temp_canon = canonicalize_best_effort(run_temp_dir);
    for dir in &denied_dirs {
        let escaped = sbpl_escape(dir)?;
        lines.push(format!("(deny file-read* (subpath \"{escaped}\"))"));
        lines.push(format!("(deny file-write* (subpath \"{escaped}\"))"));
    }

    if let Some(ref ws) = workspace_canon {
        push_reallowed_subpath(&mut lines, ws, &denied_dirs, !policy.read_only_workspace)?;
    }

    push_reallowed_subpath(&mut lines, &temp_canon, &denied_dirs, true)?;

    // Re-deny any sensitive directory strictly nested beneath `workspace_root` or `run_temp_dir`
    // (e.g. `<ws>/.worktrees`, or `~/.ssh` / `Keychains` / `data_dir` when `ws` is `$HOME`)
    // so SBPL last-rule-wins cannot re-expose them via the workspace subpath allow rule.
    for dir in &denied_dirs {
        let nested_in_ws = workspace_canon
            .as_deref()
            .is_some_and(|ws| dir.starts_with(ws) && dir.as_path() != ws);
        let nested_in_tmp = dir.starts_with(&temp_canon) && dir != &temp_canon;
        if nested_in_ws || nested_in_tmp {
            let escaped = sbpl_escape(dir)?;
            lines.push(format!("(deny file-read* (subpath \"{escaped}\"))"));
            lines.push(format!("(deny file-write* (subpath \"{escaped}\"))"));
        }
    }

    if let Some(ref agent_dir) = policy.agent_dir {
        let agent_canon = canonicalize_best_effort(agent_dir);
        push_reallowed_subpath(&mut lines, &agent_canon, &denied_dirs, false)?;
        let auth_file = sbpl_escape(&agent_canon.join("auth.json"))?;
        let auth_lock = sbpl_escape(&agent_canon.join("auth.json.lock"))?;
        lines.push(format!(
            "(allow file-write* (literal \"{auth_file}\") (subpath \"{auth_lock}\"))"
        ));
    }

    for ro_path in &policy.read_only_paths {
        if !is_allowed_pi_read_only_path(ro_path, policy, &home) {
            continue;
        }
        let canon = canonicalize_best_effort(ro_path);
        for ancestor in collect_ancestor_metadata_dirs(&canon, &denied_dirs) {
            let escaped = sbpl_escape(&ancestor)?;
            lines.push(format!(
                "(allow file-read-metadata (literal \"{escaped}\"))"
            ));
        }
        let escaped = sbpl_escape(&canon)?;
        if canon.is_dir() {
            lines.push(format!("(allow file-read* (subpath \"{escaped}\"))"));
        } else {
            lines.push(format!(
                "(allow file-read* (literal \"{escaped}\") (subpath \"{escaped}\"))"
            ));
        }
    }

    if let Some(ref session_file) = policy.session_file {
        let sess_canon = canonicalize_best_effort(session_file);
        for ancestor in collect_ancestor_metadata_dirs(&sess_canon, &denied_dirs) {
            let escaped = sbpl_escape(&ancestor)?;
            lines.push(format!(
                "(allow file-read-metadata (literal \"{escaped}\"))"
            ));
        }
        let escaped = sbpl_escape(&sess_canon)?;
        let dot_prefix = format!("{escaped}.");
        let lock_dir = format!("{escaped}.lock");
        lines.push(format!(
            "(allow file-read* (literal \"{escaped}\") (prefix \"{dot_prefix}\") (subpath \"{lock_dir}\"))"
        ));
        lines.push(format!(
            "(allow file-write* (literal \"{escaped}\") (prefix \"{dot_prefix}\") (subpath \"{lock_dir}\"))"
        ));
    }

    // Trailing regex denies ALWAYS win over any earlier workspace/session subpath re-allow.
    lines.push(
        "(deny file-read* (regex #\"(^|/)\\.noexp_secret$\" #\"(^|/)\\.noexp_palace_[^/]+\\.secret$\" #\"(^|/)(noexp_workspace|app)\\.db([-._][^/]*)?$\"))".to_string(),
    );
    lines.push(
        "(deny file-write* (regex #\"(^|/)\\.noexp_secret$\" #\"(^|/)\\.noexp_palace_[^/]+\\.secret$\" #\"(^|/)(noexp_workspace|app)\\.db([-._][^/]*)?$\"))".to_string(),
    );

    if !policy.allow_outbound_network {
        lines.push("(deny network*)".to_string());
        if let Some(port) = policy.loopback_proxy_port {
            lines.push(format!(
                "(allow network-outbound (remote ip \"localhost:{port}\"))"
            ));
        }
    }

    Ok(lines.join("\n"))
}

fn prepare_effective_policy(
    spec: &PiLaunchSpec,
    verified: &VerifiedPiBinary,
) -> Result<PiSandboxPolicy, PiError> {
    let mut policy = spec.sandbox.clone();
    if policy.workspace_root.is_none() {
        policy.workspace_root = Some(spec.cwd.clone());
    }
    if policy.agent_dir.is_none() {
        policy.agent_dir = spec.agent_dir.clone();
    }
    if policy.session_file.is_none() {
        policy.session_file = spec.session.session_file().map(Path::to_path_buf);
    }

    if let Some(ref agent_dir) = policy.agent_dir {
        fs::create_dir_all(agent_dir).map_err(|err| PiError::SandboxUnavailable {
            detail: format!(
                "failed to prepare pi agent_dir '{}': {err}",
                agent_dir.display()
            ),
        })?;
        let auth_json = agent_dir.join("auth.json");
        if !auth_json.exists() {
            fs::write(&auth_json, b"{}\n").map_err(|err| PiError::SandboxUnavailable {
                detail: format!("failed to initialize '{}': {err}", auth_json.display()),
            })?;
        }
    }
    if let Some(ref session_file) = policy.session_file {
        if let Some(parent) = session_file.parent() {
            fs::create_dir_all(parent).map_err(|err| PiError::SandboxUnavailable {
                detail: format!(
                    "failed to prepare pi session directory '{}': {err}",
                    parent.display()
                ),
            })?;
        }
    }

    policy.read_only_paths.push(verified.path.clone());
    if let Some(ref pkg_dir) = verified.package_dir {
        policy.read_only_paths.push(pkg_dir.clone());
    }
    policy.read_only_paths.push(spec.bundled_extension.clone());
    if let Some(ext_parent) = spec.bundled_extension.parent() {
        if let Some(home) = kernel::home_dir() {
            let canon_parent = canonicalize_best_effort(ext_parent);
            if is_allowed_pi_read_only_path(&canon_parent, &policy, &home) {
                policy.read_only_paths.push(canon_parent);
            }
        }
    }
    for skill in &spec.skills {
        policy.read_only_paths.push(skill.clone());
    }
    Ok(policy)
}

#[cfg(target_os = "linux")]
fn build_linux_bwrap_invocation(
    policy: &PiSandboxPolicy,
    run_temp_dir: &Path,
    pi_bin: &Path,
    pi_args: &[String],
) -> Result<(PathBuf, Vec<String>), PiError> {
    if !Path::new(LINUX_BWRAP_BIN).is_file() {
        return Err(PiError::SandboxUnavailable {
            detail: format!("bubblewrap binary not found at {LINUX_BWRAP_BIN}"),
        });
    }
    let home = kernel::home_dir().ok_or_else(|| PiError::SandboxUnavailable {
        detail: "HOME is unset; cannot build Linux bubblewrap confinement".to_string(),
    })?;
    let ws_canon = policy
        .workspace_root
        .as_deref()
        .map(canonicalize_best_effort);
    let denied_dirs = collect_pi_denied_read_dirs(
        ws_canon.as_deref(),
        policy.data_dir.as_deref(),
        policy.default_data_dir.as_deref(),
        &home,
    );

    let mut args = vec![
        "--die-with-parent".to_string(),
        "--ro-bind".to_string(),
        "/".to_string(),
        "/".to_string(),
        "--dev".to_string(),
        "/dev".to_string(),
        "--proc".to_string(),
        "/proc".to_string(),
    ];
    let tmp_canon = canonicalize_best_effort(run_temp_dir);
    for dir in &denied_dirs {
        if dir.is_dir() {
            let s = dir.to_string_lossy().into_owned();
            args.extend(["--tmpfs".to_string(), s]);
        }
    }
    if let Some(ref ws) = ws_canon {
        let s = ws.to_string_lossy().into_owned();
        let flag = if policy.read_only_workspace {
            "--ro-bind"
        } else {
            "--bind"
        };
        args.extend([flag.to_string(), s.clone(), s]);
    }
    let tmp_s = tmp_canon.to_string_lossy().into_owned();
    args.extend(["--bind".to_string(), tmp_s.clone(), tmp_s]);

    for dir in &denied_dirs {
        let nested_in_ws = ws_canon
            .as_deref()
            .is_some_and(|ws| dir.starts_with(ws) && dir.as_path() != ws);
        let nested_in_tmp = dir.starts_with(&tmp_canon) && dir != &tmp_canon;
        if (nested_in_ws || nested_in_tmp) && dir.is_dir() {
            let s = dir.to_string_lossy().into_owned();
            args.extend(["--tmpfs".to_string(), s]);
        }
    }

    if let Some(ref agent_dir) = policy.agent_dir {
        let agent_canon = canonicalize_best_effort(agent_dir);
        let s = agent_canon.to_string_lossy().into_owned();
        args.extend(["--ro-bind".to_string(), s.clone(), s]);
        let auth_json = agent_canon.join("auth.json");
        if auth_json.exists() {
            let auth_s = auth_json.to_string_lossy().into_owned();
            args.extend(["--bind".to_string(), auth_s.clone(), auth_s]);
        }
        let auth_lock = agent_canon.join("auth.json.lock");
        if auth_lock.exists() {
            let lock_s = auth_lock.to_string_lossy().into_owned();
            args.extend(["--bind".to_string(), lock_s.clone(), lock_s]);
        }
    }
    for ro in &policy.read_only_paths {
        if ro.exists() && is_allowed_pi_read_only_path(ro, policy, &home) {
            let s = canonicalize_best_effort(ro).to_string_lossy().into_owned();
            args.extend(["--ro-bind".to_string(), s.clone(), s]);
        }
    }
    if let Some(ref session_file) = policy.session_file {
        if let Some(parent) = session_file.parent() {
            let s = canonicalize_best_effort(parent)
                .to_string_lossy()
                .into_owned();
            args.extend(["--bind".to_string(), s.clone(), s]);
        }
    }
    args.push("--".to_string());
    args.push(pi_bin.to_string_lossy().into_owned());
    args.extend(pi_args.iter().cloned());
    Ok((PathBuf::from(LINUX_BWRAP_BIN), args))
}

#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux")),
    allow(unused_variables)
)]
fn select_confined_program_and_args(
    policy: &PiSandboxPolicy,
    run_temp_dir: &Path,
    pi_bin: &Path,
    pi_args: &[String],
) -> Result<(PathBuf, Vec<String>, bool), PiError> {
    if policy.allow_unsandboxed {
        tracing::warn!(
            module = "PI",
            pi_bin = %pi_bin.display(),
            "Spawning pi outside OS filesystem sandbox after explicit caller approval"
        );
        return Ok((pi_bin.to_path_buf(), pi_args.to_vec(), false));
    }

    #[cfg(target_os = "macos")]
    {
        let sandbox_bin = resolve_sandbox_exec_binary()
            .map_err(|reason| PiError::SandboxUnavailable { detail: reason })?;
        let profile = build_pi_macos_sandbox_profile(policy, run_temp_dir)?;
        let mut full_args = Vec::with_capacity(pi_args.len() + 3);
        full_args.push("-p".to_string());
        full_args.push(profile);
        full_args.push(pi_bin.to_string_lossy().into_owned());
        full_args.extend(pi_args.iter().cloned());
        Ok((sandbox_bin, full_args, true))
    }

    #[cfg(target_os = "linux")]
    {
        let (bwrap, full_args) =
            build_linux_bwrap_invocation(policy, run_temp_dir, pi_bin, pi_args)?;
        Ok((bwrap, full_args, true))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Err(PiError::SandboxUnavailable {
            detail: format!(
                "OS filesystem confinement is unavailable on {}; explicit approval is required",
                std::env::consts::OS
            ),
        })
    }
}

/// THE single `process::spawn` entrypoint inside `crates/drivers/src/pi/` (`pnpm check` Rule 2).
pub fn spawn_confined(spec: &PiLaunchSpec) -> AppResult<ConfinedPiSpawn> {
    if !spec.cwd.is_dir() {
        return Err(PiError::SandboxUnavailable {
            detail: format!(
                "pi working directory does not exist or is not a directory: '{}'",
                spec.cwd.display()
            ),
        }
        .into());
    }

    let verified_binary = resolve_and_verify_pi_binary(
        spec.explicit_binary.as_deref(),
        &spec.search_roots,
        &spec.verification,
    )?;
    let temp_guard = PiTempDirGuard::create()?;
    let pi_args = build_pi_cli_args(spec)?;
    let effective_policy = prepare_effective_policy(spec, &verified_binary)?;
    let envs = build_pi_env(spec, &verified_binary, temp_guard.path())?;
    let cwd_canon = canonicalize_best_effort(&spec.cwd);
    let (program, full_args, sandboxed) = select_confined_program_and_args(
        &effective_policy,
        temp_guard.path(),
        &verified_binary.path,
        &pi_args,
    )?;

    let mut proc_spec = ProcessSpec::new(&program)
        .args(&full_args)
        .current_dir(&cwd_canon)
        .env_clear()
        .stdin_piped();
    for (key, value) in envs {
        proc_spec = proc_spec.env(key, value);
    }

    // Rule 2 invariant: sole `process::spawn` call in `crates/drivers/src/pi/`.
    let child = process::spawn(proc_spec).map_err(|err| PiError::Transport {
        detail: format!("failed to spawn confined pi '{}': {err}", program.display()),
    })?;

    Ok(ConfinedPiSpawn {
        child,
        verified_binary,
        sandboxed,
        argv: pi_args,
        _temp_dir_guard: temp_guard,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_env_guard_blocks_all_secret_token_and_app_keys() {
        for bad in [
            "OPENAI_API_KEY",
            "anthropic_api_key",
            "PROXY_TOKEN",
            "NOEXP_GATEWAY_KEY",
            "NOEXP_PI_BRIDGE_TOKEN",
            "MY_SECRET_VALUE",
            "BEARER_AUTH",
            "SSH_AUTH_SOCK",
            "GH_TOKEN",
            "",
        ] {
            assert!(
                is_forbidden_pi_env_key(bad),
                "expected '{bad}' to be rejected by forbidden env filter"
            );
        }
        for good in ["CI", "TZ", "RUST_BACKTRACE", "CUSTOM_LOCALE"] {
            assert!(
                !is_forbidden_pi_env_key(good),
                "expected '{good}' to be permitted"
            );
        }
    }
}
