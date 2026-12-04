//! 职责：实现 `drivers::pi` 唯一的子进程派生入口 `spawn_confined`（受 `pnpm check` 规则 2 强制约束），组装安全启动参数、环境白名单与 OS 沙箱。
//! 边界与依赖：位于 `crates/drivers/src/pi`，复用 `crate::terminal::sandbox` 的 macOS SBPL 辅助函数与 `crate::process::spawn`。
//! 核心不变量/约束：派生前强制通过 `resolve_and_verify_pi_binary` 校验 SHA-256；`env_clear()` 后严禁注入任何网关密钥或代理令牌；OS 沙箱阻断读取 `.noexp_secret`、`.noexp_palace_*.secret`、`~/.ssh` 与兄弟构建数据目录。

use std::collections::BTreeMap;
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

fn sandbox_err(detail: impl Into<String>) -> PiError {
    PiError::SandboxUnavailable {
        detail: detail.into(),
    }
}

/// RAII temporary directory created per confined `pi` process and deleted on drop.
pub struct PiTempDirGuard {
    path: PathBuf,
}

impl PiTempDirGuard {
    fn create() -> Result<Self, PiError> {
        let dir = std::env::temp_dir().join(format!("noexp-pi-tmp-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir)
            .map_err(|e| sandbox_err(format!("create temp dir '{}': {e}", dir.display())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(err) = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)) {
                tracing::warn!(module = "PI", path = %dir.display(), error = %err, "Failed to chmod 0700 pi temp dir");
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
        match fs::remove_dir_all(&self.path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(module = "PI", path = %self.path.display(), error = %err, "Failed to remove pi temp dir");
            }
            _ => {}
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
    return resolve_sandbox_exec_binary()
        .map(|_| SandboxAvailability::Available)
        .unwrap_or_else(|reason| SandboxAvailability::Unavailable { reason });
    #[cfg(target_os = "linux")]
    return if Path::new(LINUX_BWRAP_BIN).is_file() {
        SandboxAvailability::Available
    } else {
        SandboxAvailability::Unavailable {
            reason: format!("bubblewrap binary not found at {LINUX_BWRAP_BIN}"),
        }
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    SandboxAvailability::Unavailable {
        reason: format!(
            "filesystem sandbox requires macOS Seatbelt or Linux bubblewrap (host: {})",
            std::env::consts::OS
        ),
    }
}

fn safe_host_env_keys(is_windows: bool) -> impl Iterator<Item = &'static str> {
    if is_windows {
        "PATH|HOME|USERPROFILE|SYSTEMROOT|SYSTEMDRIVE|COMSPEC|PATHEXT|APPDATA|LOCALAPPDATA|WINDIR"
    } else {
        "PATH|HOME|LANG|LC_ALL|LC_CTYPE|TERM|USER|LOGNAME|SHELL"
    }
    .split('|')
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
    concat!(
        "API_KEY|APIKEY|SECRET|TOKEN|PASSWORD|PASSWD|CREDENTIAL|BEARER|AUTHORIZATION|",
        "PRIVATE_KEY|OPENAI_|ANTHROPIC_|GEMINI_|GOOGLE_API|AZURE_OPENAI|AWS_SECRET|",
        "AWS_SESSION|GITHUB_|GH_TOKEN|SSH_AUTH_SOCK"
    )
    .split('|')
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
            return Err(sandbox_err(format!(
                "refused to pass forbidden credential or internal env key '{key}' to pi"
            )));
        }
    }

    let mut env_map: BTreeMap<String, OsString> = BTreeMap::new();
    for key in safe_host_env_keys(cfg!(windows)) {
        if let Some(val) = std::env::var_os(key) {
            env_map.insert(key.to_string(), val);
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
    for (k, v) in [
        ("PI_OFFLINE", "1"),
        ("PI_SKIP_VERSION_CHECK", "1"),
        ("NO_PROXY", "127.0.0.1,localhost,::1"),
        ("no_proxy", "127.0.0.1,localhost,::1"),
    ] {
        env_map.insert(k.to_string(), OsString::from(v));
    }
    if let Some(ref pkg_dir) = verified_binary.package_dir {
        env_map.insert("PI_PACKAGE_DIR".into(), pkg_dir.as_os_str().to_os_string());
    }
    if spec.sandbox.hook_active {
        env_map.insert(kernel::env::HOOK_ACTIVE.name.into(), OsString::from("1"));
    }

    Ok(env_map
        .into_iter()
        .map(|(k, v)| (OsString::from(k), v))
        .collect())
}

/// Builds the mandatory confined CLI argument vector for `pi`.
pub fn build_pi_cli_args(spec: &PiLaunchSpec) -> Result<Vec<String>, PiError> {
    if !spec.bundled_extension.is_file() {
        return Err(sandbox_err(format!(
            "bundled pi extension does not exist: '{}'",
            spec.bundled_extension.display()
        )));
    }
    let ext_canon = canonicalize_best_effort(&spec.bundled_extension);
    let mut args: Vec<String> =
        "--mode rpc --offline --no-approve --no-extensions --no-skills --no-prompt-templates --no-context-files -e"
            .split_whitespace()
            .map(str::to_owned)
            .collect();
    args.push(ext_canon.to_string_lossy().into_owned());
    if spec.enable_builtin_mcp {
        args.extend(["-e".into(), "builtin:mcp".into()]);
    } else {
        args.push("--no-mcp".into());
    }
    if let Some(ref agent_dir) = spec.agent_dir {
        let dir_canon = canonicalize_best_effort(agent_dir);
        args.extend(["--agent-dir".into(), dir_canon.to_string_lossy().into()]);
    }
    match &spec.session {
        PiSessionTarget::Ephemeral => args.push("--no-session".into()),
        PiSessionTarget::Persistent {
            session_file,
            session_dir,
        } => {
            if let Some(dir) = session_dir {
                let d = canonicalize_best_effort(dir);
                args.extend(["--session-dir".into(), d.to_string_lossy().into()]);
            }
            let f = canonicalize_best_effort(session_file);
            args.extend(["--session".into(), f.to_string_lossy().into()]);
        }
    }
    for skill_path in &spec.skills {
        let canon = canonicalize_best_effort(skill_path);
        args.extend(["--skill".into(), canon.to_string_lossy().into()]);
    }
    for (flag, val) in [
        ("--provider", spec.provider.as_deref()),
        ("--model", spec.model.as_deref()),
        ("--thinking", spec.thinking_level.as_deref()),
        ("--system-prompt", spec.system_prompt.as_deref()),
    ] {
        if let Some(v) = val {
            args.extend([flag.into(), v.to_owned()]);
        }
    }
    if !spec.tools.is_empty() {
        args.extend(["--tools".into(), spec.tools.join(",")]);
    }
    if !spec.exclude_tools.is_empty() {
        args.extend(["--exclude-tools".into(), spec.exclude_tools.join(",")]);
    }
    for prompt_extra in &spec.append_system_prompts {
        args.extend(["--append-system-prompt".into(), prompt_extra.clone()]);
    }
    Ok(args)
}

fn sbpl_escape(path: &Path) -> Result<String, PiError> {
    escape_sbpl_str(path).map_err(|msg| sandbox_err(format!("{msg}: '{}'", path.display())))
}

fn push_sbpl_ancestors(
    lines: &mut Vec<String>,
    target: &Path,
    denied_dirs: &[PathBuf],
) -> Result<(), PiError> {
    for ancestor in collect_ancestor_metadata_dirs(target, denied_dirs) {
        let escaped = sbpl_escape(&ancestor)?;
        lines.push(format!(
            "(allow file-read-metadata (literal \"{escaped}\"))"
        ));
    }
    Ok(())
}

fn push_reallowed_subpath(
    lines: &mut Vec<String>,
    target: &Path,
    denied_dirs: &[PathBuf],
    writable: bool,
) -> Result<(), PiError> {
    let canon = canonicalize_best_effort(target);
    push_sbpl_ancestors(lines, &canon, denied_dirs)?;
    let escaped = sbpl_escape(&canon)?;
    lines.push(format!("(allow file-read* (subpath \"{escaped}\"))"));
    if writable {
        lines.push(format!("(allow file-write* (subpath \"{escaped}\"))"));
    }
    Ok(())
}

fn has_db_or_secret_suffix(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with('.') || rest.starts_with('-') || rest.starts_with('_')
}

fn is_protected_secret_or_db_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower
        .strip_prefix(".noexp_secret")
        .is_some_and(has_db_or_secret_suffix)
    {
        return true;
    }
    if let Some(rest) = lower.strip_prefix(".noexp_palace_") {
        if rest
            .find(".secret")
            .is_some_and(|i| i > 0 && has_db_or_secret_suffix(&rest[i + 7..]))
        {
            return true;
        }
    }
    ["noexp_workspace.db", "app.db"]
        .iter()
        .any(|&db| lower.strip_prefix(db).is_some_and(has_db_or_secret_suffix))
}

fn is_protected_secret_or_db_filename(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_protected_secret_or_db_name)
}

fn strip_denied_prefix<'a>(path: &'a Path, denied: &Path) -> Option<Option<Vec<&'a str>>> {
    let mut p_it = path.components();
    for dc in denied.components() {
        let pc = p_it.next()?;
        let eq = if cfg!(any(target_os = "macos", windows)) {
            pc.as_os_str().eq_ignore_ascii_case(dc.as_os_str())
        } else {
            pc == dc
        };
        if !eq {
            return None;
        }
    }
    Some(
        p_it.map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect(),
    )
}

fn is_allowed_workspace_inside_denied_dir(
    rel: &[&str],
    denied: &Path,
    dd_canon: Option<&Path>,
) -> bool {
    !rel.is_empty()
        && (denied.file_name().and_then(|n| n.to_str()) == Some(".worktrees")
            || dd_canon.is_some_and(|dd| {
                denied == dd
                    && matches!(
                        rel,
                        ["pi", "scratch", ..]
                            | ["worktrees", _, ..]
                            | ["Documents", "noexp", _, ..]
                    )
            }))
}

fn validate_workspace_and_temp_roots(
    ws_canon: Option<&Path>,
    temp_canon: &Path,
    denied_dirs: &[PathBuf],
    dd_canon: Option<&Path>,
) -> Result<(), PiError> {
    for denied in denied_dirs {
        if let Some(ws) = ws_canon {
            if let Some(rel_opt) = strip_denied_prefix(ws, denied) {
                if !rel_opt
                    .is_some_and(|r| is_allowed_workspace_inside_denied_dir(&r, denied, dd_canon))
                {
                    return Err(sandbox_err(format!(
                        "refused workspace_root '{}' inside sensitive dir '{}'",
                        ws.display(),
                        denied.display()
                    )));
                }
            }
        }
        if strip_denied_prefix(temp_canon, denied).is_some() {
            return Err(sandbox_err(format!(
                "refused temp dir '{}' inside sensitive dir '{}'",
                temp_canon.display(),
                denied.display()
            )));
        }
    }
    Ok(())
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
    if let Some(ws) = workspace_canon {
        if ws.file_name().and_then(|n| n.to_str()) == Some(".worktrees") {
            denied.push(ws.to_path_buf());
        }
    }
    for rel in [".aws", ".gnupg", ".kube", ".docker", ".config/gcloud"] {
        denied.push(home_canon.join(rel));
    }
    for id in kernel::BUILD_APP_IDENTIFIERS {
        denied.push(home_canon.join(".local/share").join(id));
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
    let dd_canon = policy.data_dir.as_deref().map(canonicalize_best_effort);
    for denied in &denied_dirs {
        if denied.starts_with(&canon) {
            return false;
        }
        if canon.starts_with(denied) {
            let allowed_managed = dd_canon.as_deref().is_some_and(|dd| {
                dd == denied
                    && (canon.starts_with(dd.join("pi/skills"))
                        || canon.starts_with(dd.join("pi/extension")))
            });
            if !allowed_managed {
                return false;
            }
        }
    }
    true
}

fn push_sbpl_deny_subpath(lines: &mut Vec<String>, dir: &Path) -> Result<(), PiError> {
    let escaped = sbpl_escape(dir)?;
    lines.push(format!("(deny file-read* (subpath \"{escaped}\"))"));
    lines.push(format!("(deny file-write* (subpath \"{escaped}\"))"));
    Ok(())
}

/// Builds the macOS Seatbelt (`sandbox-exec -p`) profile confining `pi`.
pub fn build_pi_macos_sandbox_profile(
    policy: &PiSandboxPolicy,
    run_temp_dir: &Path,
) -> Result<String, PiError> {
    let home = kernel::home_dir()
        .ok_or_else(|| sandbox_err("neither HOME nor USERPROFILE names a directory"))?;
    let ws_canon = policy
        .workspace_root
        .as_deref()
        .map(canonicalize_best_effort);
    let dd_canon = policy.data_dir.as_deref().map(canonicalize_best_effort);
    let temp_canon = canonicalize_best_effort(run_temp_dir);
    let denied_dirs = collect_pi_denied_read_dirs(
        ws_canon.as_deref(),
        policy.data_dir.as_deref(),
        policy.default_data_dir.as_deref(),
        &home,
    );
    validate_workspace_and_temp_roots(
        ws_canon.as_deref(),
        &temp_canon,
        &denied_dirs,
        dd_canon.as_deref(),
    )?;

    let mut lines = vec![
        "(version 1)".into(),
        "(allow default)".into(),
        "(deny file-write*)".into(),
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\"))".into(),
    ];
    for dir in &denied_dirs {
        push_sbpl_deny_subpath(&mut lines, dir)?;
    }
    if let Some(ref ws) = ws_canon {
        push_reallowed_subpath(&mut lines, ws, &denied_dirs, !policy.read_only_workspace)?;
    }
    push_reallowed_subpath(&mut lines, &temp_canon, &denied_dirs, true)?;

    for dir in &denied_dirs {
        let in_ws = ws_canon
            .as_deref()
            .is_some_and(|ws| dir.starts_with(ws) && dir.as_path() != ws);
        if in_ws || (dir.starts_with(&temp_canon) && dir != &temp_canon) {
            push_sbpl_deny_subpath(&mut lines, dir)?;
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
        if canon.is_dir() {
            push_reallowed_subpath(&mut lines, &canon, &denied_dirs, false)?;
        } else {
            push_sbpl_ancestors(&mut lines, &canon, &denied_dirs)?;
            let escaped = sbpl_escape(&canon)?;
            lines.push(format!(
                "(allow file-read* (literal \"{escaped}\") (subpath \"{escaped}\"))"
            ));
        }
    }
    if let Some(ref session_file) = policy.session_file {
        let sess_canon = canonicalize_best_effort(session_file);
        push_sbpl_ancestors(&mut lines, &sess_canon, &denied_dirs)?;
        let escaped = sbpl_escape(&sess_canon)?;
        let (dot_prefix, lock_dir) = (format!("{escaped}."), format!("{escaped}.lock"));
        for action in ["file-read*", "file-write*"] {
            lines.push(format!(
                "(allow {action} (literal \"{escaped}\") (prefix \"{dot_prefix}\") (subpath \"{lock_dir}\"))"
            ));
        }
    }
    const SBPL_SECRET_REGEXES: &str = concat!(
        "#\"(^|/)\\.[Nn][Oo][Ee][Xx][Pp]_[Ss][Ee][Cc][Rr][Ee][Tt]([-._][^/]*)?$\" ",
        "#\"(^|/)\\.[Nn][Oo][Ee][Xx][Pp]_[Pp][Aa][Ll][Aa][Cc][Ee]_[^/]+\\.[Ss][Ee][Cc][Rr][Ee][Tt]([-._][^/]*)?$\" ",
        "#\"(^|/)([Nn][Oo][Ee][Xx][Pp]_[Ww][Oo][Rr][Kk][Ss][Pp][Aa][Cc][Ee]|[Aa][Pp][Pp])\\.[Dd][Bb]([-._][^/]*)?$\""
    );
    lines.push(format!("(deny file-read* (regex {SBPL_SECRET_REGEXES}))"));
    lines.push(format!("(deny file-write* (regex {SBPL_SECRET_REGEXES}))"));
    if !policy.allow_outbound_network {
        lines.push("(deny network*)".into());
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
    policy
        .workspace_root
        .get_or_insert_with(|| spec.cwd.clone());
    if policy.agent_dir.is_none() {
        policy.agent_dir.clone_from(&spec.agent_dir);
    }
    if policy.session_file.is_none() {
        policy.session_file = spec.session.session_file().map(Path::to_path_buf);
    }
    if let Some(ref agent_dir) = policy.agent_dir {
        fs::create_dir_all(agent_dir).map_err(|e| {
            sandbox_err(format!("prepare agent_dir '{}': {e}", agent_dir.display()))
        })?;
        let auth_json = agent_dir.join("auth.json");
        if !auth_json.exists() {
            fs::write(&auth_json, b"{}\n")
                .map_err(|e| sandbox_err(format!("init '{}': {e}", auth_json.display())))?;
        }
    }
    if let Some(parent) = policy.session_file.as_deref().and_then(Path::parent) {
        fs::create_dir_all(parent)
            .map_err(|e| sandbox_err(format!("prepare session dir '{}': {e}", parent.display())))?;
    }
    policy
        .read_only_paths
        .extend([verified.path.clone(), spec.bundled_extension.clone()]);
    policy.read_only_paths.extend(verified.package_dir.clone());
    if let (Some(ext_parent), Some(home)) = (spec.bundled_extension.parent(), kernel::home_dir()) {
        let canon_parent = canonicalize_best_effort(ext_parent);
        if is_allowed_pi_read_only_path(&canon_parent, &policy, &home) {
            policy.read_only_paths.push(canon_parent);
        }
    }
    policy.read_only_paths.extend(spec.skills.iter().cloned());
    Ok(policy)
}

fn collect_protected_files_for_bwrap(root: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0_usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 2048 {
                return;
            }
            let path = entry.path();
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                continue;
            };
            if is_protected_secret_or_db_name(name) {
                out.push(path);
                continue;
            }
            if recursive
                && !matches!(name, ".git" | "node_modules" | "target" | ".worktrees")
                && entry.file_type().is_ok_and(|ft| ft.is_dir())
            {
                stack.push(path);
            }
        }
    }
}

fn validate_isolated_bwrap_session_dir(
    session_file: &Path,
    denied_dirs: &[PathBuf],
    data_dir_canon: Option<&Path>,
    ws_canon: Option<&Path>,
) -> Result<PathBuf, PiError> {
    let sess_canon = canonicalize_best_effort(session_file);
    let sess_name = sess_canon
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| sandbox_err(format!("invalid session file '{}'", session_file.display())))?;
    let parent = sess_canon
        .parent()
        .filter(|p| p.parent().is_some())
        .ok_or_else(|| {
            sandbox_err(format!(
                "refused root parent for '{}'",
                session_file.display()
            ))
        })?;
    let parent_is_shared_sessions = parent
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("sessions"))
        || data_dir_canon.is_some_and(|dd| {
            parent == dd || parent == dd.join("pi") || parent == dd.join("pi").join("sessions")
        });
    if parent_is_shared_sessions
        || denied_dirs.iter().any(|d| d == parent)
        || ws_canon.is_some_and(|ws| ws == parent)
    {
        return Err(sandbox_err(format!(
            "refused shared/sensitive session parent '{}' for bwrap",
            parent.display()
        )));
    }
    if let Ok(entries) = fs::read_dir(parent) {
        let dot_prefix = format!("{sess_name}.");
        for entry in entries.flatten() {
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                continue;
            };
            if name != sess_name && !name.starts_with(&dot_prefix) && name.ends_with(".jsonl") {
                return Err(sandbox_err(format!(
                    "refused session dir '{}' with sibling session '{name}'",
                    parent.display()
                )));
            }
        }
    }
    Ok(parent.to_path_buf())
}

fn push_same_bind(args: &mut Vec<String>, flag: &str, path: &Path) {
    let s = path.to_string_lossy().into_owned();
    args.extend([flag.to_owned(), s.clone(), s]);
}

fn push_bwrap_denied_target(
    args: &mut Vec<String>,
    remount_ro: &mut Vec<String>,
    target: &Path,
    under_writable_mount: bool,
) {
    let s = target.to_string_lossy().into_owned();
    if target.is_dir() || (!target.exists() && under_writable_mount) {
        args.extend(["--tmpfs".into(), s.clone()]);
        if !remount_ro.contains(&s) {
            remount_ro.push(s);
        }
    } else if target.symlink_metadata().is_ok() {
        args.extend(["--ro-bind".into(), "/dev/null".into(), s]);
    }
}

/// Builds the Linux `bwrap` argument vector enforcing filesystem, session, and network confinement.
// integration-test-hook: crates/drivers/tests/pi_sandbox_tests.rs verifies Linux bwrap confinement flags.
pub fn build_pi_linux_bwrap_args(
    policy: &PiSandboxPolicy,
    run_temp_dir: &Path,
    home: &Path,
    pi_bin: &Path,
    pi_args: &[String],
) -> Result<Vec<String>, PiError> {
    if !policy.allow_outbound_network && policy.loopback_proxy_port.is_some() {
        return Err(PiError::SandboxUnavailable {
            detail: "Linux bubblewrap --unshare-net isolates loopback namespaces and cannot reach TCP loopback proxy while allow_outbound_network is false".to_string(),
        });
    }
    let ws_canon = policy
        .workspace_root
        .as_deref()
        .map(canonicalize_best_effort);
    let data_dir_canon = policy.data_dir.as_deref().map(canonicalize_best_effort);
    let tmp_canon = canonicalize_best_effort(run_temp_dir);
    let denied_dirs = collect_pi_denied_read_dirs(
        ws_canon.as_deref(),
        policy.data_dir.as_deref(),
        policy.default_data_dir.as_deref(),
        home,
    );
    validate_workspace_and_temp_roots(
        ws_canon.as_deref(),
        &tmp_canon,
        &denied_dirs,
        data_dir_canon.as_deref(),
    )?;
    let isolated_sess_dir = match policy.session_file.as_deref() {
        Some(sf) => Some(validate_isolated_bwrap_session_dir(
            sf,
            &denied_dirs,
            data_dir_canon.as_deref(),
            ws_canon.as_deref(),
        )?),
        None => None,
    };

    let mut args = vec!["--die-with-parent".to_string()];
    if !policy.allow_outbound_network {
        args.push("--unshare-net".to_string());
    }
    for tok in ["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"] {
        args.push(tok.to_owned());
    }

    let mut remount_ro: Vec<String> = Vec::new();
    for dir in &denied_dirs {
        push_bwrap_denied_target(&mut args, &mut remount_ro, dir, false);
    }
    if let Some(ref ws) = ws_canon {
        let ws_flag = if policy.read_only_workspace {
            "--ro-bind"
        } else {
            "--bind"
        };
        push_same_bind(&mut args, ws_flag, ws);
    }
    push_same_bind(&mut args, "--bind", &tmp_canon);

    for dir in &denied_dirs {
        let in_ws = ws_canon
            .as_deref()
            .is_some_and(|ws| dir.starts_with(ws) && dir.as_path() != ws);
        let in_tmp = dir.starts_with(&tmp_canon) && dir != &tmp_canon;
        if in_ws || in_tmp {
            let writable = (in_ws && !policy.read_only_workspace) || in_tmp;
            push_bwrap_denied_target(&mut args, &mut remount_ro, dir, writable);
        }
    }
    if let Some(ref agent_dir) = policy.agent_dir {
        let agent_canon = canonicalize_best_effort(agent_dir);
        push_same_bind(&mut args, "--ro-bind", &agent_canon);
        for name in ["auth.json", "auth.json.lock"] {
            let p = agent_canon.join(name);
            if p.exists() {
                push_same_bind(&mut args, "--bind", &p);
            }
        }
    }
    for ro in &policy.read_only_paths {
        if ro.exists() && is_allowed_pi_read_only_path(ro, policy, home) {
            push_same_bind(&mut args, "--ro-bind", &canonicalize_best_effort(ro));
        }
    }
    if let Some(ref sess_parent) = isolated_sess_dir {
        push_same_bind(&mut args, "--bind", sess_parent);
    }
    let mut protected_files = Vec::new();
    if let Some(ref ws) = ws_canon {
        collect_protected_files_for_bwrap(ws, true, &mut protected_files);
    }
    if let Some(ref sess_parent) = isolated_sess_dir {
        collect_protected_files_for_bwrap(sess_parent, false, &mut protected_files);
    }
    protected_files.sort();
    protected_files.dedup();
    for p in protected_files {
        push_bwrap_denied_target(&mut args, &mut remount_ro, &p, false);
    }
    for ro_dir in remount_ro {
        args.extend(["--remount-ro".into(), ro_dir]);
    }

    args.push("--".into());
    args.push(pi_bin.to_string_lossy().into_owned());
    args.extend(pi_args.iter().cloned());
    Ok(args)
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
        tracing::warn!(module = "PI", pi_bin = %pi_bin.display(), "Spawning pi outside OS sandbox after approval");
        return Ok((pi_bin.to_path_buf(), pi_args.to_vec(), false));
    }
    #[cfg(target_os = "macos")]
    {
        let sandbox_bin = resolve_sandbox_exec_binary().map_err(sandbox_err)?;
        let profile = build_pi_macos_sandbox_profile(policy, run_temp_dir)?;
        let mut full_args = vec!["-p".into(), profile, pi_bin.to_string_lossy().into_owned()];
        full_args.extend(pi_args.iter().cloned());
        Ok((sandbox_bin, full_args, true))
    }
    #[cfg(target_os = "linux")]
    {
        if !Path::new(LINUX_BWRAP_BIN).is_file() {
            return Err(sandbox_err(format!(
                "bubblewrap not found at {LINUX_BWRAP_BIN}"
            )));
        }
        let home = kernel::home_dir().ok_or_else(|| {
            sandbox_err("HOME is unset; cannot build Linux bubblewrap confinement")
        })?;
        let full_args = build_pi_linux_bwrap_args(policy, run_temp_dir, &home, pi_bin, pi_args)?;
        Ok((PathBuf::from(LINUX_BWRAP_BIN), full_args, true))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Err(sandbox_err(format!(
        "OS filesystem confinement is unavailable on {}; explicit approval is required",
        std::env::consts::OS
    )))
}

/// THE single `process::spawn` entrypoint inside `crates/drivers/src/pi/` (`pnpm check` Rule 2).
pub fn spawn_confined(spec: &PiLaunchSpec) -> AppResult<ConfinedPiSpawn> {
    if !spec.cwd.is_dir() {
        return Err(sandbox_err(format!(
            "pi working directory is not an existing directory: '{}'",
            spec.cwd.display()
        ))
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
