//! 职责：`drivers::pi` 沙箱纯路径策略辅助模块，提供 APFS/Windows 大小写感知敏感前缀剥离、受保护密钥/数据库文件名识别与 Linux `bwrap` 全目录有界秘密扫描。
//! 边界与依赖：位于 `crates/drivers/src/pi`，仅依赖标准库与 `PiError`，零进程派生。
//! 核心不变量/约束：任何包含 `.`/`..` 非正规分量的路径一律按敏感前缀 fail-closed 拦截；`bwrap` 扫描覆盖 `node_modules`/`.git`/`target` 且超出预算立即返回 `PI-006`。

use std::fs;
use std::path::{Component, Path, PathBuf};

use super::error::PiError;

pub const BWRAP_MAX_PROTECTED_SCAN_ENTRIES: usize = 500_000;
const BWRAP_MAX_PROTECTED_SCAN_DEPTH: usize = 64;

fn warn_sandbox_err(msg: String) -> PiError {
    tracing::warn!(module = "PI", "{msg}");
    PiError::SandboxUnavailable { detail: msg }
}

fn has_db_or_secret_suffix(rest: &str) -> bool {
    rest.is_empty() || matches!(rest.as_bytes()[0], b'.' | b'-' | b'_')
}

pub(super) fn is_protected_secret_or_db_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix(".noexp_palace_") {
        if rest
            .find(".secret")
            .is_some_and(|i| i > 0 && has_db_or_secret_suffix(&rest[i + 7..]))
        {
            return true;
        }
    }
    [".noexp_secret", "noexp_workspace.db", "app.db"]
        .iter()
        .any(|&p| lower.strip_prefix(p).is_some_and(has_db_or_secret_suffix))
}

pub(super) fn is_protected_secret_or_db_filename(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_protected_secret_or_db_name)
}

pub(super) fn has_non_normal_component(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    path.components()
        .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
        || raw.contains("/./")
        || raw.ends_with("/.")
        || raw.contains("\\.\\")
        || raw.ends_with("\\.")
}

pub(super) fn strip_denied_prefix<'a>(
    path: &'a Path,
    denied: &Path,
) -> Option<Option<Vec<&'a str>>> {
    if has_non_normal_component(path) || has_non_normal_component(denied) {
        return None;
    }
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
    let normal_str = |c: Component<'a>| match c {
        Component::Normal(s) => s.to_str(),
        _ => None,
    };
    Some(p_it.map(normal_str).collect())
}

/// Returns `true` if `path` lies under (or equals) `denied` under host filesystem case rules,
/// or fail-closed if either path contains unresolved `.`/`..` components.
pub fn is_under_denied_prefix(path: &Path, denied: &Path) -> bool {
    has_non_normal_component(path)
        || has_non_normal_component(denied)
        || strip_denied_prefix(path, denied).is_some()
}

pub(super) fn is_strict_subpath(path: &Path, parent: &Path) -> bool {
    strip_denied_prefix(path, parent).is_some_and(|rel| rel.is_none_or(|r| !r.is_empty()))
}

pub(super) fn is_same_dir_path(a: &Path, b: &Path) -> bool {
    strip_denied_prefix(a, b).is_some_and(|rel| rel.as_deref() == Some(&[]))
}

pub(super) fn is_allowed_workspace_inside_denied_dir(
    rel: &[&str],
    denied: &Path,
    dd: Option<&Path>,
) -> bool {
    !rel.is_empty()
        && (denied.file_name().and_then(|n| n.to_str()) == Some(".worktrees")
            || dd.is_some_and(|d| {
                is_same_dir_path(denied, d)
                    && matches!(
                        rel,
                        ["pi", "scratch", ..]
                            | ["worktrees", _, ..]
                            | ["Documents", "noexp", _, ..]
                    )
            }))
}

/// Walks `root` (including `.git`, `node_modules`, and `target`) to collect protected secret/DB
/// files for Linux `bwrap` `/dev/null` masking, failing closed if `max` or depth is exceeded.
pub fn collect_protected_files_bounded(
    root: &Path,
    rec: bool,
    skip: &[PathBuf],
    max: usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), PiError> {
    if !root.exists() {
        return Ok(());
    }
    let (mut stack, mut visited) = (vec![(root.to_path_buf(), 0_usize)], 0_usize);
    while let Some((dir, depth)) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(it) => it,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                tracing::debug!(module = "PI", dir = %dir.display(), error = %e, "Skipping unreadable dir");
                continue;
            }
            Err(e) => return Err(warn_sandbox_err(format!("scan '{}': {e}", dir.display()))),
        };
        for item in entries {
            let entry =
                item.map_err(|e| warn_sandbox_err(format!("entry in '{}': {e}", dir.display())))?;
            visited += 1;
            if visited > max {
                return Err(warn_sandbox_err(format!(
                    "'{}' exceeded {max} bwrap scan entries",
                    root.display()
                )));
            }
            let path = entry.path();
            if entry
                .file_name()
                .to_str()
                .is_some_and(is_protected_secret_or_db_name)
            {
                out.push(path);
            } else if rec
                && entry.file_type().is_ok_and(|ft| ft.is_dir())
                && !skip.iter().any(|d| d == &path)
            {
                if depth + 1 > BWRAP_MAX_PROTECTED_SCAN_DEPTH {
                    return Err(warn_sandbox_err(format!(
                        "'{}' exceeded max bwrap scan depth",
                        root.display()
                    )));
                }
                stack.push((path, depth + 1));
            }
        }
    }
    Ok(())
}
