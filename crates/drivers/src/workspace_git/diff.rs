//! 职责：计算工作区结构化 Git Diff（`StructuredDiff -> DiffFile -> DiffHunk -> DiffLine`，`R4`）。
//! 边界与依赖：位于 `crates/drivers/src/workspace_git`，仅用只读 `git --no-optional-locks diff` 与 `ls-files --others` 采集变更。
//! 核心不变量/约束：零临时索引读写、零 `.git/objects` 脏写、绝不修改 `HEAD` 或用户 `.git/index`；严格遵守 1 MiB 与 200 文件上限。

use std::fs;
use std::path::Path;

use kernel::{AppError, AppResult, DiffFile, DiffHunk, DiffLine, ErrorClass, StructuredDiff};
use uuid::Uuid;

use crate::workspace_git::{require_existing_dir, run_git, validate_snapshot_ref};

const EMPTY_TREE_OID: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const MAX_STRUCTURED_DIFF_BYTES: usize = 1024 * 1024;
const MAX_DIFF_FILES: usize = 200;
const GIT_BINARY_SNIFF_BYTES: usize = 8_000;

fn is_internal_worktree_path(path: &str) -> bool {
    let t = path.trim().trim_start_matches("./");
    t == ".worktrees" || t.starts_with(".worktrees/") || t.starts_with(".worktrees\\")
}

async fn resolve_head_commit(dir: &Path) -> AppResult<Option<String>> {
    let (code, out, err) = run_git(
        dir,
        &[
            "--no-optional-locks",
            "rev-parse",
            "--verify",
            "HEAD^{commit}",
        ],
    )
    .await?;
    if code == 0 && !out.trim().is_empty() {
        return Ok(Some(out.trim().to_string()));
    }
    let (sym_code, sym_out, _) =
        run_git(dir, &["--no-optional-locks", "symbolic-ref", "-q", "HEAD"]).await?;
    let branch_ref = sym_out.trim();
    if sym_code == 0 && !branch_ref.is_empty() {
        let (show_code, _, _) = run_git(
            dir,
            &[
                "--no-optional-locks",
                "show-ref",
                "--verify",
                "--quiet",
                branch_ref,
            ],
        )
        .await?;
        if show_code == 1 {
            return Ok(None);
        }
    }
    Err(AppError::coded(
        "GIT-030",
        ErrorClass::Transient,
        format!(
            "Cannot read HEAD: the repository has commits or a broken branch reference, but HEAD does not resolve to a commit ({})",
            err.trim()
        ),
    ))
}

async fn resolve_tree_oid(dir: &Path, raw_ref: &str, role: &str) -> AppResult<(String, String)> {
    let clean = validate_snapshot_ref(raw_ref)?;
    let (code, out, err) = run_git(
        dir,
        &[
            "--no-optional-locks",
            "rev-parse",
            "--verify",
            &format!("{clean}^{{tree}}"),
        ],
    )
    .await?;
    if code != 0 {
        return Err(AppError::NotFound(format!(
            "{role} diff ref not found: {clean} ({})",
            err.trim()
        )));
    }
    Ok((clean, out.trim().to_string()))
}

async fn git_diff_patch(dir: &Path, base: &str, target: Option<&str>) -> AppResult<String> {
    let mut args = vec![
        "--no-optional-locks",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--find-renames",
        "-U3",
        base,
    ];
    if let Some(t) = target {
        args.push(t);
    }
    args.extend(["--", ".", ":(exclude).worktrees"]);
    let (code, out, err) = run_git(dir, &args).await?;
    if code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff failed: {}", err.trim()),
        ));
    }
    Ok(out)
}

/// Computes a structured diff between `from_ref` (default `HEAD`, or empty tree for unborn repos)
pub async fn structured_diff(
    cwd: &str,
    from_ref: Option<&str>,
    to_ref: Option<&str>,
    scope: &str,
) -> AppResult<StructuredDiff> {
    let dir = require_existing_dir(cwd, "Structured diff cwd")?;
    let (inside_code, inside_out, _) = run_git(
        &dir,
        &["--no-optional-locks", "rev-parse", "--is-inside-work-tree"],
    )
    .await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Ok(StructuredDiff {
            scope: scope.to_string(),
            is_git_repo: false,
            base_ref: None,
            head_ref: None,
            notice: Some("This workspace is not a Git repository.".into()),
            files: Vec::new(),
        });
    }

    let head_sha = resolve_head_commit(&dir).await?;
    let mut notice = head_sha
        .is_none()
        .then(|| "Empty Git repository (no commits yet); showing working tree files.".to_string());
    let base_oid = match from_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => resolve_tree_oid(&dir, raw, "Base").await?.1,
        None => head_sha.unwrap_or_else(|| EMPTY_TREE_OID.to_string()),
    };

    let (mut files, head_label) = match to_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let (clean, target_oid) = resolve_tree_oid(&dir, raw, "Target").await?;
            let mut diff_out = git_diff_patch(&dir, &base_oid, Some(&target_oid)).await?;
            if truncate_utf8_in_place(&mut diff_out, MAX_STRUCTURED_DIFF_BYTES) {
                notice = Some("Diff output exceeded 1 MiB and was truncated for display.".into());
            }
            (parse_unified_diff(&diff_out), Some(clean))
        }
        None => {
            let ls_args = [
                "--no-optional-locks",
                "ls-files",
                "-z",
                "--others",
                "--exclude-standard",
                "--",
                ".",
                ":(exclude).worktrees",
            ];
            let (diff_res, others_res) = tokio::join!(
                git_diff_patch(&dir, &base_oid, None),
                run_git(&dir, &ls_args)
            );
            let mut diff_out = diff_res?;
            let mut truncated = truncate_utf8_in_place(&mut diff_out, MAX_STRUCTURED_DIFF_BYTES);
            let mut budget = MAX_STRUCTURED_DIFF_BYTES.saturating_sub(diff_out.len());
            let mut merged = parse_unified_diff(&diff_out);

            let (others_code, others_out, _) = others_res?;
            if others_code == 0 && !others_out.is_empty() {
                for u_rel in others_out
                    .split('\0')
                    .filter(|p| !p.is_empty() && !is_internal_worktree_path(p))
                {
                    if let Some(pos) = merged
                        .iter()
                        .position(|f| f.path == u_rel && f.status == "deleted")
                    {
                        merged.remove(pos);
                        if let Some(m) = diff_checkpoint_untracked(
                            &dir,
                            &base_oid,
                            u_rel,
                            &mut budget,
                            &mut truncated,
                        )
                        .await?
                        {
                            merged.push(m);
                        }
                        continue;
                    }
                    if truncated || merged.len() >= MAX_DIFF_FILES {
                        if merged.len() >= MAX_DIFF_FILES {
                            notice = Some(format!("Showing first {MAX_DIFF_FILES} changed files."));
                        }
                        break;
                    }
                    if let Some(added) =
                        build_untracked_added_file(&dir, u_rel, &mut budget, &mut truncated)
                    {
                        merged.push(added);
                    }
                }
                merged.sort_by(|a, b| a.path.cmp(&b.path));
            }
            if truncated {
                notice = Some("Diff output exceeded 1 MiB and was truncated for display.".into());
            }
            (merged, Some("working-tree".into()))
        }
    };

    if files.len() > MAX_DIFF_FILES {
        files.truncate(MAX_DIFF_FILES);
        notice = Some(format!("Showing first {MAX_DIFF_FILES} changed files."));
    }
    Ok(StructuredDiff {
        scope: scope.to_string(),
        is_git_repo: true,
        base_ref: Some(base_oid),
        head_ref: head_label,
        notice,
        files,
    })
}

fn truncate_utf8_in_place(s: &mut String, max_bytes: usize) -> bool {
    if s.len() <= max_bytes {
        return false;
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    true
}

fn empty_added(path: &str) -> DiffFile {
    DiffFile {
        path: path.to_string(),
        status: "added".into(),
        additions: 0,
        deletions: 0,
        hunks: Vec::new(),
    }
}

fn build_untracked_added_file(
    dir: &Path,
    u_rel: &str,
    budget: &mut usize,
    truncated: &mut bool,
) -> Option<DiffFile> {
    let full = dir.join(u_rel);
    let meta = fs::symlink_metadata(&full).ok()?;
    if !meta.is_file() {
        return None;
    }
    if usize::try_from(meta.len()).unwrap_or(usize::MAX) > *budget {
        *truncated = true;
        if *budget == 0 {
            return None;
        }
    }
    let mut bytes = fs::read(&full).ok()?;
    if bytes.len() > *budget {
        bytes.truncate(*budget);
        *budget = 0;
        *truncated = true;
    } else {
        *budget -= bytes.len();
    }
    if bytes.is_empty() || bytes[..bytes.len().min(GIT_BINARY_SNIFF_BYTES)].contains(&0) {
        return Some(empty_added(u_rel));
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(s) => s,
        Err(e) if *truncated && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        Err(_) => return Some(empty_added(u_rel)),
    };
    let raw_lines: Vec<&str> = text.lines().collect();
    let count = raw_lines.len() as u32;
    if count == 0 {
        return Some(empty_added(u_rel));
    }
    let header = if count == 1 {
        "@@ -0,0 +1 @@".into()
    } else {
        format!("@@ -0,0 +1,{count} @@")
    };
    let lines = raw_lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| DiffLine {
            kind: "add".into(),
            old_line: None,
            new_line: Some((i + 1) as u32),
            text: line.to_string(),
        })
        .collect();
    Some(DiffFile {
        path: u_rel.to_string(),
        status: "added".into(),
        additions: count,
        deletions: 0,
        hunks: vec![DiffHunk { header, lines }],
    })
}

async fn diff_checkpoint_untracked(
    dir: &Path,
    base_oid: &str,
    u_rel: &str,
    budget: &mut usize,
    truncated: &mut bool,
) -> AppResult<Option<DiffFile>> {
    let spec = format!("{base_oid}:{u_rel}");
    let rev_args = ["--no-optional-locks", "rev-parse", "--verify", &spec];
    let hash_args = ["--no-optional-locks", "hash-object", "--", u_rel];
    let (b_res, d_res) = tokio::join!(run_git(dir, &rev_args), run_git(dir, &hash_args));
    let ((b_code, b_oid, _), (d_code, d_oid, _)) = (b_res?, d_res?);
    if b_code == 0 && d_code == 0 && b_oid.trim() == d_oid.trim() {
        return Ok(None);
    }
    let (_, base_text, _) = run_git(dir, &["--no-optional-locks", "show", &spec]).await?;
    let tmp = std::env::temp_dir().join(format!("noexp-diff-base-{}", Uuid::new_v4().simple()));
    fs::write(&tmp, base_text.as_bytes())?;
    let tmp_str = tmp.to_string_lossy().into_owned();
    let (_, mut patch, _) = run_git(
        dir,
        &[
            "--no-optional-locks",
            "diff",
            "--no-index",
            "--no-color",
            "--no-ext-diff",
            "-U3",
            "--",
            &tmp_str,
            u_rel,
        ],
    )
    .await?;
    if let Err(err) = fs::remove_file(&tmp) {
        tracing::debug!(error = %err, "temp diff base cleanup skipped");
    }
    if truncate_utf8_in_place(&mut patch, *budget) {
        *budget = 0;
        *truncated = true;
    } else {
        *budget -= patch.len();
    }
    Ok(parse_unified_diff(&patch).pop().map(|mut f| {
        f.path = u_rel.to_string();
        f.status = "modified".into();
        f
    }))
}

fn unquote_git_path(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        t[1..t.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
            .replace("\\t", "\t")
    } else {
        t.to_string()
    }
}

fn header_new_path(line: &str) -> String {
    let rest = line.strip_prefix("diff --git ").unwrap_or("").trim();
    if let Some((_, right)) = rest.split_once(" b/") {
        return unquote_git_path(right);
    }
    let mut parts = rest.split_whitespace();
    let first = parts.next().unwrap_or("");
    let u = unquote_git_path(parts.next().unwrap_or(first));
    u.strip_prefix("b/").map_or(u.clone(), str::to_owned)
}

fn parse_hunk_starts(header: &str) -> (u32, u32) {
    let (mut old_s, mut new_s) = (1_u32, 1_u32);
    for tok in header.split_whitespace() {
        if let Some(r) = tok.strip_prefix('-') {
            old_s = r
                .split_once(',')
                .map_or(r, |(n, _)| n)
                .parse()
                .unwrap_or(old_s);
        } else if let Some(r) = tok.strip_prefix('+') {
            new_s = r
                .split_once(',')
                .map_or(r, |(n, _)| n)
                .parse()
                .unwrap_or(new_s);
        }
    }
    (old_s, new_s)
}

pub(crate) fn parse_unified_diff(raw: &str) -> Vec<DiffFile> {
    let (mut files, mut cur_file, mut cur_hunk) = (Vec::new(), None::<DiffFile>, None::<DiffHunk>);
    let (mut old_ln, mut new_ln) = (1_u32, 1_u32);
    let flush =
        |files: &mut Vec<DiffFile>, cf: &mut Option<DiffFile>, ch: &mut Option<DiffHunk>| {
            if let (Some(h), Some(f)) = (ch.take(), cf.as_mut()) {
                f.hunks.push(h);
            }
            if let Some(f) = cf.take() {
                files.push(f);
            }
        };

    for line in raw.lines() {
        if line.starts_with("diff --git ") {
            flush(&mut files, &mut cur_file, &mut cur_hunk);
            cur_file = Some(DiffFile {
                path: header_new_path(line),
                status: "modified".into(),
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
            });
            continue;
        }
        let Some(ref mut file) = cur_file else {
            continue;
        };
        if cur_hunk.is_none() {
            if line.starts_with("new file mode ") {
                file.status = "added".into();
            } else if line.starts_with("deleted file mode ") {
                file.status = "deleted".into();
            } else if let Some(to) = line.strip_prefix("rename to ") {
                file.status = "renamed".into();
                file.path = unquote_git_path(to);
            } else if let Some(p) = line.strip_prefix("+++ ").map(unquote_git_path) {
                if p != "/dev/null" {
                    file.path = p.strip_prefix("b/").map_or(p.clone(), str::to_owned);
                }
            } else if let Some(p) = line.strip_prefix("--- ").map(unquote_git_path) {
                if file.status == "deleted" && p != "/dev/null" {
                    file.path = p.strip_prefix("a/").map_or(p.clone(), str::to_owned);
                }
            }
            if !line.starts_with("@@ ") {
                continue;
            }
        }
        if line.starts_with("@@ ") {
            if let Some(h) = cur_hunk.take() {
                file.hunks.push(h);
            }
            (old_ln, new_ln) = parse_hunk_starts(line);
            cur_hunk = Some(DiffHunk {
                header: line.to_string(),
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(ref mut hunk) = cur_hunk {
            let push = |h: &mut DiffHunk, kind: &str, o: Option<u32>, n: Option<u32>, t: &str| {
                h.lines.push(DiffLine {
                    kind: kind.into(),
                    old_line: o,
                    new_line: n,
                    text: t.into(),
                });
            };
            if let Some(text) = line.strip_prefix('+') {
                file.additions = file.additions.saturating_add(1);
                push(hunk, "add", None, Some(new_ln), text);
                new_ln = new_ln.saturating_add(1);
            } else if let Some(text) = line.strip_prefix('-') {
                file.deletions = file.deletions.saturating_add(1);
                push(hunk, "del", Some(old_ln), None, text);
                old_ln = old_ln.saturating_add(1);
            } else if let Some(text) = line.strip_prefix(' ') {
                push(hunk, "context", Some(old_ln), Some(new_ln), text);
                old_ln = old_ln.saturating_add(1);
                new_ln = new_ln.saturating_add(1);
            }
        }
    }
    flush(&mut files, &mut cur_file, &mut cur_hunk);
    files
}
