//! Read-only view of the last commit below the bound folder. Callers pass paths that already
//! passed the workspace relative-path guard; Git resolves them against `cwd` like `ls`.
use std::ffi::OsStr;
use std::path::Path;

use kernel::{AppError, AppResult, ErrorClass, WorkspaceFileEntry};

use super::{require_existing_dir, run_git_output};

struct TreeEntry {
    is_dir: bool,
    oid: String,
    size: u64,
    path: String,
}

async fn git(dir: &Path, args: &[&str]) -> AppResult<Vec<u8>> {
    // Literal pathspecs: a committed name such as `*.txt` must match only itself.
    let output = run_git_output(
        dir,
        None,
        args,
        &[("GIT_LITERAL_PATHSPECS", OsStr::new("1"))],
    )
    .await?;
    if !output.status.success() {
        return Err(AppError::coded(
            "GIT-028",
            ErrorClass::UserFixable,
            format!(
                "Cannot read the last commit: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

async fn head(dir: &Path) -> AppResult<String> {
    let output = run_git_output(
        dir,
        None,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        &[],
    )
    .await?;
    if !output.status.success() {
        return Err(AppError::coded(
            "GIT-028",
            ErrorClass::UserFixable,
            "This folder has no commit yet. Commit once to browse the last commit.",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `ls-tree -l -z` records: `<mode> <type> <oid> <size>\t<path>`. Only folders and regular
/// files are shown; links and submodules are not part of the read-only file view.
async fn ls_tree(dir: &Path, commit: &str, path: Option<&str>) -> AppResult<Vec<TreeEntry>> {
    let mut args = vec!["ls-tree", "-l", "-z", commit];
    if let Some(path) = path {
        args.extend(["--", path]);
    }
    let out = git(dir, &args).await?;
    let mut entries = Vec::new();
    for record in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let record = std::str::from_utf8(record)
            .map_err(|_| AppError::InvalidInput("A committed name is not valid UTF-8".into()))?;
        let (header, path) = record.split_once('\t').ok_or_else(|| {
            AppError::Internal(format!("Unexpected git ls-tree record: {record}"))
        })?;
        let fields: Vec<&str> = header.split_whitespace().collect();
        let [mode, _, oid, size] = fields[..] else {
            return Err(AppError::Internal(format!(
                "Unexpected git ls-tree record: {record}"
            )));
        };
        let is_dir = mode == "040000";
        if !is_dir && mode != "100644" && mode != "100755" {
            continue;
        }
        let size = if is_dir {
            0
        } else {
            size.parse()
                .map_err(|_| AppError::Internal(format!("Unexpected git ls-tree size: {record}")))?
        };
        entries.push(TreeEntry {
            is_dir,
            oid: oid.to_owned(),
            size,
            path: path.to_owned(),
        });
    }
    Ok(entries)
}

fn not_committed(path: &str) -> AppError {
    AppError::coded(
        "GIT-028",
        ErrorClass::UserFixable,
        format!("'{path}' is not a file or folder in the last commit"),
    )
}

pub(super) async fn list_entries(cwd: &str, rel_dir: &str) -> AppResult<Vec<WorkspaceFileEntry>> {
    let dir = require_existing_dir(cwd, "Workspace")?;
    let commit = head(&dir).await?;
    let prefix = if rel_dir.is_empty() {
        None
    } else {
        match ls_tree(&dir, &commit, Some(rel_dir)).await?.as_slice() {
            [entry] if entry.is_dir && entry.path == rel_dir => Some(format!("{rel_dir}/")),
            _ => return Err(not_committed(rel_dir)),
        }
    };
    let mut entries: Vec<WorkspaceFileEntry> = ls_tree(&dir, &commit, prefix.as_deref())
        .await?
        .into_iter()
        .map(|entry| WorkspaceFileEntry {
            name: entry
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&entry.path)
                .to_owned(),
            rel_path: entry.path,
            is_dir: entry.is_dir,
            size_bytes: entry.size,
            git_status: None,
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
    Ok(entries)
}

pub(super) async fn read_file(
    cwd: &str,
    rel_path: &str,
    max_bytes: u64,
) -> AppResult<(String, u64, Option<Vec<u8>>)> {
    let dir = require_existing_dir(cwd, "Workspace")?;
    let commit = head(&dir).await?;
    let entry = match ls_tree(&dir, &commit, Some(rel_path)).await?.as_slice() {
        [entry] if !entry.is_dir && entry.path == rel_path => (entry.oid.clone(), entry.size),
        _ => return Err(not_committed(rel_path)),
    };
    let (oid, size) = entry;
    let bytes = if size > max_bytes {
        None
    } else {
        Some(git(&dir, &["cat-file", "blob", &oid]).await?)
    };
    Ok((commit, size, bytes))
}
