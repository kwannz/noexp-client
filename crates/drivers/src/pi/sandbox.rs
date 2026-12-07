//! 职责：实现 `drivers::pi` 唯一的子进程派生入口 `spawn_confined`（受 `pnpm check` 规则 2 强制约束），组装安全启动参数、环境白名单与 OS 沙箱。
//! 边界与依赖：位于 `crates/drivers/src/pi`，复用 `crate::terminal::sandbox` 的 macOS SBPL 辅助函数与 `crate::process::spawn`。
//! 核心不变量/约束：派生前强制通过 `resolve_and_verify_pi_binary` 校验 SHA-256；`env_clear()` 后严禁注入任何网关密钥或代理令牌；OS 沙箱在 APFS/Linux 下失败闭合阻断读取 `.noexp_secret`、`.noexp_palace_*.secret`、`app.db*`、`~/.ssh` 与兄弟构建数据目录。

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use kernel::{AppResult, SandboxAvailability};

use super::error::PiError;
use super::manifest::{resolve_and_verify_pi_binary, PiBinaryVerification, VerifiedPiBinary};
pub use super::policy::{
    collect_protected_files_bounded, is_under_denied_prefix, BWRAP_MAX_PROTECTED_SCAN_ENTRIES,
};
use super::policy::{
    has_non_normal_component, is_allowed_workspace_inside_denied_dir,
    is_protected_secret_or_db_filename, is_same_dir_path, is_strict_subpath, strip_denied_prefix,
};
use crate::process::{self, ManagedChild, ProcessSpec};
#[cfg(target_os = "macos")]
use crate::terminal::sandbox::resolve_sandbox_exec_binary;
use crate::terminal::sandbox::{
    canonicalize_best_effort, collect_ancestor_metadata_dirs, collect_sensitive_host_read_dirs,
    escape_sbpl_str,
};

#[cfg(target_os = "linux")]
const LINUX_BWRAP_BIN: &str = "/usr/bin/bwrap";

#[cfg(all(test, target_os = "linux"))]
#[path = "sandbox_linux_tests.rs"]
mod linux_tests;

fn sandbox_err(detail: impl Into<String>) -> PiError {
    PiError::SandboxUnavailable {
        detail: detail.into(),
    }
}

fn io_sandbox_err(op: &str, path: &Path, err: std::io::Error) -> PiError {
    sandbox_err(format!("{op} '{}': {err}", path.display()))
}

/// RAII temporary directory created per confined `pi` process and deleted on drop.
pub struct PiTempDirGuard {
    path: PathBuf,
}

impl PiTempDirGuard {
    fn create() -> Result<Self, PiError> {
        let dir = std::env::temp_dir().join(format!("noexp-pi-tmp-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).map_err(|e| io_sandbox_err("create temp dir", &dir, e))?;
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
        if let Err(e) = fs::remove_dir_all(&self.path)
            .err()
            .filter(|e| e.kind() != std::io::ErrorKind::NotFound)
            .map_or(Ok(()), Err)
        {
            tracing::warn!(module = "PI", path = %self.path.display(), error = %e, "Failed to remove pi temp dir");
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
    pub proxy_uds_path: Option<PathBuf>,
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
    let upper = key.trim().to_ascii_uppercase();
    // Derive the `NOEXP_` prefix from the registry entry so Rule 19 remains literal-clean.
    let pfx = kernel::env::PI_BIN
        .name
        .split_inclusive('_')
        .next()
        .unwrap_or("NOEXP");
    upper.is_empty()
        || upper.starts_with(pfx)
        || concat!(
            "API_KEY|APIKEY|SECRET|TOKEN|PASSWORD|PASSWD|CREDENTIAL|BEARER|AUTHORIZATION|",
            "PRIVATE_KEY|OPENAI_|ANTHROPIC_|GEMINI_|GOOGLE_API|AZURE_OPENAI|AWS_SECRET|",
            "AWS_SESSION|GITHUB_|GH_TOKEN|SSH_AUTH_SOCK"
        )
        .split('|')
        .any(|needle| upper.contains(needle))
}

/// Derives `(PI_GATEWAY_UDS, PI_GATEWAY_PORT)` for the in-sandbox loopback-to-UDS relay when
/// Linux `bwrap --unshare-net` isolates host loopback (`!allow_outbound_network`).
pub fn pi_linux_uds_relay_env(pol: &PiSandboxPolicy) -> Option<(String, String)> {
    if pol.allow_outbound_network {
        return None;
    }
    let (port, uds) = (pol.loopback_proxy_port?, pol.proxy_uds_path.as_deref()?);
    let uc = canonicalize_best_effort(uds);
    (uds.is_absolute() && !has_non_normal_component(uds) && !has_non_normal_component(&uc))
        .then(|| (uc.to_string_lossy().into_owned(), port.to_string()))
}

/// Builds the clean `env_clear()` allowlist for `pi`, failing closed if `extra_env` contains secret-like keys.
pub fn build_pi_env(
    spec: &PiLaunchSpec,
    vb: &VerifiedPiBinary,
    tmp: &Path,
) -> Result<Vec<(OsString, OsString)>, PiError> {
    if let Some(bad) = spec.extra_env.keys().find(|k| is_forbidden_pi_env_key(k)) {
        return Err(sandbox_err(format!(
            "refused forbidden env key '{bad}' for pi"
        )));
    }
    let mut env_map: BTreeMap<String, OsString> = safe_host_env_keys(cfg!(windows))
        .filter_map(|k| std::env::var_os(k).map(|v| (k.to_string(), v)))
        .collect();
    for (k, v) in &spec.extra_env {
        env_map.insert(k.trim().to_string(), OsString::from(v));
    }
    let tmp_os = tmp.as_os_str().to_os_string();
    env_map.insert("TMPDIR".into(), tmp_os.clone());
    if cfg!(windows) {
        env_map.extend([("TEMP".into(), tmp_os.clone()), ("TMP".into(), tmp_os)]);
    }
    for (k, v) in [
        ("PI_OFFLINE", "1"),
        ("PI_SKIP_VERSION_CHECK", "1"),
        ("NO_PROXY", "127.0.0.1,localhost,::1"),
        ("no_proxy", "127.0.0.1,localhost,::1"),
    ] {
        env_map.insert(k.into(), OsString::from(v));
    }
    if let Some(ref pkg_dir) = vb.package_dir {
        env_map.insert("PI_PACKAGE_DIR".into(), pkg_dir.as_os_str().to_os_string());
    }
    if cfg!(target_os = "linux") {
        if let Some((uds, port)) = pi_linux_uds_relay_env(&spec.sandbox) {
            env_map.insert("PI_GATEWAY_UDS".into(), uds.into());
            env_map.insert("PI_GATEWAY_PORT".into(), port.into());
        }
    }
    if spec.sandbox.hook_active {
        env_map.insert(kernel::env::HOOK_ACTIVE.name.into(), OsString::from("1"));
    }
    Ok(env_map.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

/// Builds the mandatory confined CLI argument vector for `pi`.
pub fn build_pi_cli_args(spec: &PiLaunchSpec) -> Result<Vec<String>, PiError> {
    if !spec.bundled_extension.is_file() {
        return Err(sandbox_err(format!(
            "bundled pi extension does not exist: '{}'",
            spec.bundled_extension.display()
        )));
    }
    let canon_str = |p: &Path| canonicalize_best_effort(p).to_string_lossy().into_owned();
    let mut args: Vec<String> =
        "--mode rpc --offline --no-approve --no-extensions --no-skills --no-prompt-templates --no-context-files -e"
            .split_whitespace()
            .map(str::to_owned)
            .collect();
    args.push(canon_str(&spec.bundled_extension));
    if spec.enable_builtin_mcp {
        args.extend(["-e".into(), "builtin:mcp".into()]);
    } else {
        args.push("--no-mcp".into());
    }
    if let Some(ref d) = spec.agent_dir {
        args.extend(["--agent-dir".into(), canon_str(d)]);
    }
    match &spec.session {
        PiSessionTarget::Ephemeral => args.push("--no-session".into()),
        PiSessionTarget::Persistent {
            session_file,
            session_dir,
        } => {
            if let Some(d) = session_dir {
                args.extend(["--session-dir".into(), canon_str(d)]);
            }
            args.extend(["--session".into(), canon_str(session_file)]);
        }
    }
    for s in &spec.skills {
        args.extend(["--skill".into(), canon_str(s)]);
    }
    for (f, v) in [
        ("--provider", spec.provider.as_deref()),
        ("--model", spec.model.as_deref()),
        ("--thinking", spec.thinking_level.as_deref()),
        ("--system-prompt", spec.system_prompt.as_deref()),
    ] {
        if let Some(v) = v {
            args.extend([f.into(), v.to_owned()]);
        }
    }
    for (f, list) in [
        ("--tools", &spec.tools),
        ("--exclude-tools", &spec.exclude_tools),
    ] {
        if !list.is_empty() {
            args.extend([f.into(), list.join(",")]);
        }
    }
    for extra in &spec.append_system_prompts {
        args.extend(["--append-system-prompt".into(), extra.clone()]);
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

struct PolicyPaths {
    ws_canon: Option<PathBuf>,
    dd_canon: Option<PathBuf>,
    tmp_canon: PathBuf,
    denied_dirs: Vec<PathBuf>,
}

fn resolve_policy_paths(
    pol: &PiSandboxPolicy,
    tmp_dir: &Path,
    home: &Path,
) -> Result<PolicyPaths, PiError> {
    let ws_canon = pol.workspace_root.as_deref().map(canonicalize_best_effort);
    let dd_canon = pol.data_dir.as_deref().map(canonicalize_best_effort);
    let tmp_canon = canonicalize_best_effort(tmp_dir);
    let (ws_ref, dd_ref) = (ws_canon.as_deref(), dd_canon.as_deref());
    let denied_dirs = collect_pi_denied_read_dirs(
        ws_ref,
        pol.data_dir.as_deref(),
        pol.default_data_dir.as_deref(),
        home,
    );
    if ws_ref.is_some_and(has_non_normal_component) || has_non_normal_component(&tmp_canon) {
        return Err(sandbox_err("refused non-normalized workspace or temp root"));
    }
    for d in &denied_dirs {
        if let Some((ws, rel)) = ws_ref.and_then(|ws| strip_denied_prefix(ws, d).map(|r| (ws, r))) {
            if !rel.is_some_and(|r| is_allowed_workspace_inside_denied_dir(&r, d, dd_ref)) {
                return Err(sandbox_err(format!(
                    "refused workspace_root '{}'",
                    ws.display()
                )));
            }
        }
        if is_under_denied_prefix(&tmp_canon, d) {
            return Err(sandbox_err(format!(
                "refused temp dir '{}'",
                tmp_canon.display()
            )));
        }
    }
    Ok(PolicyPaths {
        ws_canon,
        dd_canon,
        tmp_canon,
        denied_dirs,
    })
}

/// Collects all host credential and app-state directories denied for `pi` reads/writes.
pub fn collect_pi_denied_read_dirs(
    ws: Option<&Path>,
    dd: Option<&Path>,
    def_dd: Option<&Path>,
    home: &Path,
) -> Vec<PathBuf> {
    let hc = canonicalize_best_effort(home);
    let mut denied = collect_sensitive_host_read_dirs(ws, dd, def_dd, &hc);
    if let Some(w) = ws.filter(|w| w.file_name().and_then(|n| n.to_str()) == Some(".worktrees")) {
        denied.push(w.to_path_buf());
    }
    denied.extend([".aws", ".gnupg", ".kube", ".docker", ".config/gcloud"].map(|r| hc.join(r)));
    for id in kernel::BUILD_APP_IDENTIFIERS {
        denied.extend([
            hc.join(".local/share").join(id),
            hc.join(".config").join(id),
        ]);
    }
    denied.sort();
    denied.dedup();
    denied
}

fn check_ro_against_denied(cand: &Path, denied_dirs: &[PathBuf], dd: Option<&Path>) -> bool {
    if !cand.is_absolute()
        || has_non_normal_component(cand)
        || is_protected_secret_or_db_filename(cand)
    {
        return false;
    }
    let canon = canonicalize_best_effort(cand);
    if has_non_normal_component(&canon) || is_protected_secret_or_db_filename(&canon) {
        return false;
    }
    for d in denied_dirs {
        if is_under_denied_prefix(d, &canon) {
            return false;
        }
        if let Some(rel_opt) = strip_denied_prefix(&canon, d) {
            let ok = rel_opt.is_some_and(|r| {
                dd.is_some_and(|x| is_same_dir_path(d, x))
                    && matches!(r.as_slice(), ["pi", "skills", ..] | ["pi", "extension", ..])
            });
            if !ok {
                return false;
            }
        }
    }
    true
}

/// Returns `true` iff `candidate` may be re-exposed via `PiSandboxPolicy::read_only_paths`.
pub fn is_allowed_pi_read_only_path(cand: &Path, pol: &PiSandboxPolicy, home: &Path) -> bool {
    let ws = pol.workspace_root.as_deref().map(canonicalize_best_effort);
    let dd = pol.data_dir.as_deref().map(canonicalize_best_effort);
    let denied = collect_pi_denied_read_dirs(
        ws.as_deref(),
        pol.data_dir.as_deref(),
        pol.default_data_dir.as_deref(),
        home,
    );
    check_ro_against_denied(cand, &denied, dd.as_deref())
}

fn push_sbpl_deny_subpath(lines: &mut Vec<String>, dir: &Path) -> Result<(), PiError> {
    let escaped = sbpl_escape(dir)?;
    lines.push(format!("(deny file-read* (subpath \"{escaped}\"))"));
    lines.push(format!("(deny file-write* (subpath \"{escaped}\"))"));
    Ok(())
}

/// Builds the macOS Seatbelt (`sandbox-exec -p`) profile confining `pi`.
pub fn build_pi_macos_sandbox_profile(
    pol: &PiSandboxPolicy,
    tmp_dir: &Path,
) -> Result<String, PiError> {
    let home = kernel::home_dir().ok_or_else(|| sandbox_err("HOME is unset"))?;
    let p = resolve_policy_paths(pol, tmp_dir, &home)?;
    let mut lines = vec![
        "(version 1)".into(),
        "(allow default)".into(),
        "(deny file-write*)".into(),
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\"))".into(),
    ];
    for dir in &p.denied_dirs {
        push_sbpl_deny_subpath(&mut lines, dir)?;
    }
    if let Some(ref ws) = p.ws_canon {
        push_reallowed_subpath(&mut lines, ws, &p.denied_dirs, !pol.read_only_workspace)?;
    }
    push_reallowed_subpath(&mut lines, &p.tmp_canon, &p.denied_dirs, true)?;

    for dir in &p.denied_dirs {
        if p.ws_canon
            .as_deref()
            .is_some_and(|ws| is_strict_subpath(dir, ws))
            || is_strict_subpath(dir, &p.tmp_canon)
        {
            push_sbpl_deny_subpath(&mut lines, dir)?;
            if let Some(ws) = p.ws_canon.as_deref() {
                if let Some(Some(rel)) = strip_denied_prefix(dir, ws)
                    .filter(|r| r.as_ref().is_some_and(|v| !v.is_empty()))
                {
                    let rebased = rel.iter().fold(ws.to_path_buf(), |a, s| a.join(s));
                    if rebased != *dir {
                        push_sbpl_deny_subpath(&mut lines, &rebased)?;
                    }
                }
            }
        }
    }
    if let Some(ref ad) = pol.agent_dir {
        let ac = canonicalize_best_effort(ad);
        push_reallowed_subpath(&mut lines, &ac, &p.denied_dirs, false)?;
        let (af, al) = (
            sbpl_escape(&ac.join("auth.json"))?,
            sbpl_escape(&ac.join("auth.json.lock"))?,
        );
        lines.push(format!(
            "(allow file-write* (literal \"{af}\") (subpath \"{al}\"))"
        ));
    }
    for ro in &pol.read_only_paths {
        if !check_ro_against_denied(ro, &p.denied_dirs, p.dd_canon.as_deref()) {
            continue;
        }
        let canon = canonicalize_best_effort(ro);
        if canon.is_dir() {
            push_reallowed_subpath(&mut lines, &canon, &p.denied_dirs, false)?;
        } else {
            push_sbpl_ancestors(&mut lines, &canon, &p.denied_dirs)?;
            let esc = sbpl_escape(&canon)?;
            lines.push(format!(
                "(allow file-read* (literal \"{esc}\") (subpath \"{esc}\"))"
            ));
        }
    }
    if let Some(ref sf) = pol.session_file {
        let sc = canonicalize_best_effort(sf);
        push_sbpl_ancestors(&mut lines, &sc, &p.denied_dirs)?;
        let esc = sbpl_escape(&sc)?;
        for act in ["file-read*", "file-write*"] {
            lines.push(format!(
                "(allow {act} (literal \"{esc}\") (prefix \"{esc}.\") (subpath \"{esc}.lock\"))"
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
    if !pol.allow_outbound_network {
        lines.push("(deny network*)".into());
        if let Some(port) = pol.loopback_proxy_port {
            lines.push(format!(
                "(allow network-outbound (remote ip \"localhost:{port}\"))"
            ));
        }
    }
    Ok(lines.join("\n"))
}

fn prepare_effective_policy(
    spec: &PiLaunchSpec,
    v: &VerifiedPiBinary,
) -> Result<PiSandboxPolicy, PiError> {
    let mut pol = spec.sandbox.clone();
    pol.workspace_root.get_or_insert_with(|| spec.cwd.clone());
    if pol.agent_dir.is_none() {
        pol.agent_dir.clone_from(&spec.agent_dir);
    }
    if pol.session_file.is_none() {
        pol.session_file = spec.session.session_file().map(Path::to_path_buf);
    }
    if let Some(ref ad) = pol.agent_dir {
        fs::create_dir_all(ad).map_err(|e| io_sandbox_err("prepare agent_dir", ad, e))?;
        let auth = ad.join("auth.json");
        if !auth.exists() {
            fs::write(&auth, b"{}\n").map_err(|e| io_sandbox_err("init", &auth, e))?;
        }
    }
    if let Some(parent) = pol.session_file.as_deref().and_then(Path::parent) {
        fs::create_dir_all(parent).map_err(|e| io_sandbox_err("prepare session dir", parent, e))?;
    }
    pol.read_only_paths
        .extend([v.path.clone(), spec.bundled_extension.clone()]);
    pol.read_only_paths.extend(v.package_dir.clone());
    if let (Some(ext_dir), Some(home)) = (spec.bundled_extension.parent(), kernel::home_dir()) {
        let cp = canonicalize_best_effort(ext_dir);
        if is_allowed_pi_read_only_path(&cp, &pol, &home) {
            pol.read_only_paths.push(cp);
        }
    }
    let existing_ro_dirs: Vec<PathBuf> = pol
        .read_only_paths
        .iter()
        .map(|p| canonicalize_best_effort(p))
        .filter(|p| p.is_dir())
        .collect();
    for skill in &spec.skills {
        let canon = canonicalize_best_effort(skill);
        if !existing_ro_dirs
            .iter()
            .any(|existing| canon.starts_with(existing))
        {
            pol.read_only_paths.push(canon);
        }
    }
    Ok(pol)
}

fn isolated_bwrap_sess_dir(sf: &Path, p: &PolicyPaths) -> Result<PathBuf, PiError> {
    let sc = canonicalize_best_effort(sf);
    let sname = sc
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| sandbox_err(format!("invalid session file '{}'", sf.display())))?;
    let dir = sc
        .parent()
        .filter(|d| d.parent().is_some())
        .ok_or_else(|| sandbox_err(format!("refused root parent for '{}'", sf.display())))?;
    let shared = dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("sessions"))
        || p.dd_canon
            .as_deref()
            .is_some_and(|d| dir == d || dir == d.join("pi") || dir == d.join("pi/sessions"));
    if shared
        || p.denied_dirs.iter().any(|d| d == dir)
        || p.ws_canon.as_deref().is_some_and(|w| w == dir)
    {
        return Err(sandbox_err(format!(
            "refused shared/sensitive session parent '{}'",
            dir.display()
        )));
    }
    if let Ok(entries) = fs::read_dir(dir) {
        let dot = format!("{sname}.");
        for n in entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
        {
            if n != sname && !n.starts_with(&dot) && n.ends_with(".jsonl") {
                return Err(sandbox_err(format!(
                    "refused session dir '{}' with sibling '{n}'",
                    dir.display()
                )));
            }
        }
    }
    Ok(dir.to_path_buf())
}

fn push_same_bind(args: &mut Vec<String>, flag: &str, path: &Path) {
    let s = path.to_string_lossy().into_owned();
    args.extend([flag.to_owned(), s.clone(), s]);
}

fn push_bwrap_deny(
    args: &mut Vec<String>,
    ro_dirs: &mut Vec<String>,
    target: &Path,
    writable_parent: bool,
) {
    let s = target.to_string_lossy().into_owned();
    if target.is_dir() || (!target.exists() && writable_parent) {
        args.extend(["--tmpfs".into(), s.clone()]);
        if !ro_dirs.contains(&s) {
            ro_dirs.push(s);
        }
    } else if target.symlink_metadata().is_ok() {
        args.extend(["--ro-bind".into(), "/dev/null".into(), s]);
    }
}

fn resolve_bwrap_proxy_uds(
    pol: &PiSandboxPolicy,
    denied: &[PathBuf],
) -> Result<Option<PathBuf>, PiError> {
    if pol.allow_outbound_network || pol.loopback_proxy_port.is_none() {
        return Ok(None);
    }
    let uds = pol.proxy_uds_path.as_deref().ok_or_else(|| {
        sandbox_err("Linux bubblewrap --unshare-net requires proxy_uds_path when loopback_proxy_port is set")
    })?;
    let uc = canonicalize_best_effort(uds);
    if !uds.is_absolute()
        || has_non_normal_component(uds)
        || has_non_normal_component(&uc)
        || uds.symlink_metadata().is_err()
        || denied
            .iter()
            .any(|d| is_under_denied_prefix(uds, d) || is_under_denied_prefix(&uc, d))
    {
        return Err(sandbox_err(format!(
            "refused proxy_uds_path '{}'",
            uds.display()
        )));
    }
    Ok(Some(uc))
}

/// Builds the Linux `bwrap` argument vector enforcing filesystem, session, and network confinement.
// integration-test-hook: crates/drivers/tests/pi_sandbox_tests.rs verifies Linux bwrap confinement flags.
pub fn build_pi_linux_bwrap_args(
    pol: &PiSandboxPolicy,
    tmp_dir: &Path,
    home: &Path,
    pi_bin: &Path,
    pi_args: &[String],
) -> Result<Vec<String>, PiError> {
    let p = resolve_policy_paths(pol, tmp_dir, home)?;
    let proxy_uds = resolve_bwrap_proxy_uds(pol, &p.denied_dirs)?;
    let sess_dir = pol
        .session_file
        .as_deref()
        .map(|sf| isolated_bwrap_sess_dir(sf, &p))
        .transpose()?;
    let mut args = vec!["--die-with-parent".to_string()];
    if !pol.allow_outbound_network {
        args.push("--unshare-net".to_string());
    }
    args.extend(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"].map(str::to_owned));

    let mut ro_dirs: Vec<String> = Vec::new();
    for dir in &p.denied_dirs {
        push_bwrap_deny(&mut args, &mut ro_dirs, dir, false);
    }
    if let Some(ref uds) = proxy_uds {
        push_same_bind(&mut args, "--bind", uds);
    }
    if let Some(ref ws) = p.ws_canon {
        let f = if pol.read_only_workspace {
            "--ro-bind"
        } else {
            "--bind"
        };
        push_same_bind(&mut args, f, ws);
    }
    push_same_bind(&mut args, "--bind", &p.tmp_canon);

    for dir in &p.denied_dirs {
        let in_ws = p
            .ws_canon
            .as_deref()
            .is_some_and(|w| is_strict_subpath(dir, w));
        let in_tmp = is_strict_subpath(dir, &p.tmp_canon);
        if in_ws || in_tmp {
            let wp = (in_ws && !pol.read_only_workspace) || in_tmp;
            push_bwrap_deny(&mut args, &mut ro_dirs, dir, wp);
        }
    }
    if let Some(ref ad) = pol.agent_dir {
        let ac = canonicalize_best_effort(ad);
        push_same_bind(&mut args, "--ro-bind", &ac);
        for ap in ["auth.json", "auth.json.lock"].map(|n| ac.join(n)) {
            if ap.exists() {
                push_same_bind(&mut args, "--bind", &ap);
            }
        }
    }
    for ro in &pol.read_only_paths {
        if ro.exists() && check_ro_against_denied(ro, &p.denied_dirs, p.dd_canon.as_deref()) {
            push_same_bind(&mut args, "--ro-bind", &canonicalize_best_effort(ro));
        }
    }
    if let Some(ref sd) = sess_dir {
        push_same_bind(&mut args, "--bind", sd);
    }
    let (mut pf, cap) = (Vec::new(), BWRAP_MAX_PROTECTED_SCAN_ENTRIES);
    if let Some(ref ws) = p.ws_canon {
        collect_protected_files_bounded(ws, true, &p.denied_dirs, cap, &mut pf)?;
    }
    if let Some(ref sd) = sess_dir {
        collect_protected_files_bounded(sd, false, &p.denied_dirs, cap, &mut pf)?;
    }
    pf.sort();
    pf.dedup();
    for f in pf {
        push_bwrap_deny(&mut args, &mut ro_dirs, &f, false);
    }
    for d in ro_dirs {
        args.extend(["--remount-ro".into(), d]);
    }
    args.extend(["--".into(), pi_bin.to_string_lossy().into_owned()]);
    args.extend(pi_args.iter().cloned());
    Ok(args)
}

#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux")),
    allow(unused_variables)
)]
fn select_confined_program_and_args(
    pol: &PiSandboxPolicy,
    tmp_dir: &Path,
    pi_bin: &Path,
    pi_args: &[String],
) -> Result<(PathBuf, Vec<String>, bool), PiError> {
    if pol.allow_unsandboxed {
        tracing::warn!(module = "PI", pi_bin = %pi_bin.display(), "Spawning pi outside OS sandbox after approval");
        return Ok((pi_bin.to_path_buf(), pi_args.to_vec(), false));
    }
    #[cfg(target_os = "macos")]
    {
        let bin = resolve_sandbox_exec_binary().map_err(sandbox_err)?;
        let prof = build_pi_macos_sandbox_profile(pol, tmp_dir)?;
        let mut full = vec!["-p".into(), prof, pi_bin.to_string_lossy().into_owned()];
        full.extend(pi_args.iter().cloned());
        Ok((bin, full, true))
    }
    #[cfg(target_os = "linux")]
    {
        if !Path::new(LINUX_BWRAP_BIN).is_file() {
            return Err(sandbox_err(format!(
                "bubblewrap not found at {LINUX_BWRAP_BIN}"
            )));
        }
        let home = kernel::home_dir().ok_or_else(|| sandbox_err("HOME is unset"))?;
        let full = build_pi_linux_bwrap_args(pol, tmp_dir, &home, pi_bin, pi_args)?;
        Ok((PathBuf::from(LINUX_BWRAP_BIN), full, true))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Err(sandbox_err(format!(
        "OS sandbox unavailable on {}",
        std::env::consts::OS
    )))
}

/// THE single `process::spawn` entrypoint inside `crates/drivers/src/pi/` (`pnpm check` Rule 2).
pub fn spawn_confined(spec: &PiLaunchSpec) -> AppResult<ConfinedPiSpawn> {
    if !spec.cwd.is_dir() {
        return Err(sandbox_err(format!(
            "pi cwd is not a directory: '{}'",
            spec.cwd.display()
        ))
        .into());
    }
    let vb = resolve_and_verify_pi_binary(
        spec.explicit_binary.as_deref(),
        &spec.search_roots,
        &spec.verification,
    )?;
    let tmp = PiTempDirGuard::create()?;
    let argv = build_pi_cli_args(spec)?;
    let pol = prepare_effective_policy(spec, &vb)?;
    let envs = build_pi_env(spec, &vb, tmp.path())?;
    let (prog, full, sandboxed) =
        select_confined_program_and_args(&pol, tmp.path(), &vb.path, &argv)?;
    let base = ProcessSpec::new(&prog)
        .args(&full)
        .current_dir(canonicalize_best_effort(&spec.cwd))
        .env_clear()
        .stdin_piped();
    let ps = envs.into_iter().fold(base, |s, (k, v)| s.env(k, v));
    // Rule 2 invariant: sole `process::spawn` call in `crates/drivers/src/pi/`.
    let child = process::spawn(ps).map_err(|e| PiError::Transport {
        detail: format!("failed to spawn confined pi '{}': {e}", prog.display()),
    })?;
    Ok(ConfinedPiSpawn {
        child,
        verified_binary: vb,
        sandboxed,
        argv,
        _temp_dir_guard: tmp,
    })
}
