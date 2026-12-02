//! The sandboxed, `.gitignore`-respecting file walk behind `workspace_glob` and `workspace_grep`:
//! every visited directory and file passes the workspace sandbox and sensitive-path checks,
//! `.git/` and `.worktrees/` are skipped, and nested `.gitignore` files are parsed into scoped
//! rules (negation, directory-only and anchored patterns).

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use regex::Regex;

use crate::guard::grounding::normalize_rel_string;
use crate::guard::resolve_sandboxed_path;
use crate::guard::workspace_files::WorkspaceDirectory;
use crate::guard::workspace_sandbox::check_sensitive_path;
use kernel::AppResult;

use super::{compile_glob_regex, is_reserved_internal_dir};

const MAX_WALK_FILES: usize = 50_000;

pub(super) struct WalkedFile {
    pub(super) rel_path: String,
    pub(super) mtime_nanos: u128,
}

#[derive(Clone)]
struct GitignoreRule {
    negated: bool,
    dir_only: bool,
    anchored: bool,
    regex: Regex,
}

#[derive(Clone)]
struct GitignoreScope {
    base_rel: String,
    rules: Vec<GitignoreRule>,
}

pub(super) fn walk_workspace_files(
    directory: &WorkspaceDirectory,
    workspace_root: &Path,
    canonical_root: &Path,
    start_dir: &Path,
    include_hidden: bool,
) -> AppResult<Vec<WalkedFile>> {
    // Load ancestor `.gitignore` scopes from `canonical_root` down to `start_dir`.
    let mut scopes: Vec<GitignoreScope> = Vec::new();
    let mut ancestor_dirs: Vec<PathBuf> = Vec::new();
    let mut cursor = Some(start_dir);
    while let Some(dir) = cursor {
        ancestor_dirs.push(dir.to_path_buf());
        if dir == canonical_root {
            break;
        }
        cursor = dir.parent();
    }
    ancestor_dirs.reverse();
    for dir in &ancestor_dirs {
        if let Some(scope) = load_gitignore_scope(directory, dir, canonical_root) {
            scopes.push(scope);
        }
    }

    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    visited_dirs.insert(start_dir.to_path_buf());
    let mut files: Vec<WalkedFile> = Vec::new();

    walk_dir_recursive(
        directory,
        workspace_root,
        canonical_root,
        start_dir,
        include_hidden,
        &mut scopes,
        &mut visited_dirs,
        &mut files,
    );
    Ok(files)
}

fn walk_dir_recursive(
    directory: &WorkspaceDirectory,
    workspace_root: &Path,
    canonical_root: &Path,
    dir: &Path,
    include_hidden: bool,
    scopes: &mut Vec<GitignoreScope>,
    visited_dirs: &mut HashSet<PathBuf>,
    files: &mut Vec<WalkedFile>,
) {
    if files.len() >= MAX_WALK_FILES {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<fs::DirEntry> = Vec::new();
    for entry_res in read_dir {
        if let Ok(entry) = entry_res {
            entries.push(entry);
        }
    }
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if files.len() >= MAX_WALK_FILES {
            return;
        }
        let file_name_os = entry.file_name();
        let file_name = file_name_os.to_string_lossy();
        if is_reserved_internal_dir(&file_name) {
            continue;
        }
        if !include_hidden && file_name.starts_with('.') {
            continue;
        }

        let entry_path = entry.path();
        let Ok(sym_meta) = fs::symlink_metadata(&entry_path) else {
            continue;
        };

        // Every candidate (including symlinks) MUST pass resolve_sandboxed_path + check_sensitive_path.
        let Ok(resolved) = resolve_sandboxed_path(workspace_root, &entry_path, false) else {
            continue;
        };
        let rel_path_obj = match resolved.strip_prefix(canonical_root) {
            Ok(r) => r,
            Err(_) => &resolved,
        };
        if check_sensitive_path(rel_path_obj, false).is_some() {
            continue;
        }
        if rel_path_obj.components().any(|c| match c {
            Component::Normal(p) => is_reserved_internal_dir(&p.to_string_lossy()),
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => false,
        }) {
            continue;
        }

        let rel_str = normalize_rel_string(&rel_path_obj.to_string_lossy());
        if rel_str.is_empty() {
            continue;
        }

        // Determine actual target metadata (following validated in-sandbox symlink).
        let target_meta = if sym_meta.file_type().is_symlink() {
            match fs::metadata(&resolved) {
                Ok(m) => m,
                Err(_) => continue,
            }
        } else {
            sym_meta
        };

        let is_dir = target_meta.is_dir();
        if is_ignored_by_scopes(scopes, &rel_str, &file_name, is_dir) {
            continue;
        }

        if is_dir {
            if !visited_dirs.insert(resolved.clone()) {
                continue;
            }
            let pushed_scope = load_gitignore_scope(directory, &resolved, canonical_root);
            let has_pushed = pushed_scope.is_some();
            if let Some(scope) = pushed_scope {
                scopes.push(scope);
            }
            walk_dir_recursive(
                directory,
                workspace_root,
                canonical_root,
                &resolved,
                include_hidden,
                scopes,
                visited_dirs,
                files,
            );
            if has_pushed {
                scopes.pop();
            }
        } else if target_meta.is_file() {
            let mtime_nanos = match target_meta.modified() {
                Ok(modified) => match modified.duration_since(UNIX_EPOCH) {
                    Ok(dur) => dur.as_nanos(),
                    Err(_) => 0,
                },
                Err(err) => {
                    tracing::debug!(
                        code = "WKS-023",
                        path = %rel_str,
                        error = %err,
                        "Failed to read mtime while sorting workspace search results"
                    );
                    0
                }
            };
            files.push(WalkedFile {
                rel_path: rel_str,
                mtime_nanos,
            });
        }
    }
}

fn load_gitignore_scope(
    directory: &WorkspaceDirectory,
    dir: &Path,
    canonical_root: &Path,
) -> Option<GitignoreScope> {
    let rel = match dir.strip_prefix(canonical_root) {
        Ok(relative) => relative,
        Err(err) => {
            tracing::warn!(code="WKS-048", error=%err, "Ignore scope is outside the workspace");
            return None;
        }
    };
    let gitignore_path = rel.join(".gitignore");
    let raw = match directory.discover_text(&gitignore_path) {
        Ok(Some(text)) => text,
        Ok(None) => return None,
        Err(err) => {
            tracing::warn!(code = "WKS-024", path = %gitignore_path.display(), error = %err,
                "Cannot read a workspace ignore file");
            return None;
        }
    };
    let base_rel = normalize_rel_string(&rel.to_string_lossy());
    let mut rules = Vec::new();
    for raw_line in raw.lines() {
        if let Some(rule) = parse_gitignore_line(raw_line) {
            rules.push(rule);
        }
    }
    if rules.is_empty() {
        None
    } else {
        Some(GitignoreScope { base_rel, rules })
    }
}

fn parse_gitignore_line(raw_line: &str) -> Option<GitignoreRule> {
    let trimmed_end = raw_line.trim_end_matches(['\r', '\n']);
    if trimmed_end.trim().is_empty() || trimmed_end.starts_with('#') {
        return None;
    }
    // Trim unescaped trailing spaces.
    let mut line = trimmed_end.to_string();
    while line.ends_with(' ') && !line.ends_with("\\ ") {
        line.pop();
    }
    if line.is_empty() {
        return None;
    }
    let (negated, mut pattern) = if let Some(rest) = line.strip_prefix('!') {
        (true, rest.to_string())
    } else {
        (false, line)
    };
    if let Some(rest) = pattern
        .strip_prefix("\\#")
        .or_else(|| pattern.strip_prefix("\\!"))
    {
        pattern = format!("{}{rest}", &pattern[1..2]);
    }
    let dir_only = pattern.ends_with('/');
    if dir_only {
        pattern.pop();
    }
    if pattern.is_empty() {
        return None;
    }
    let anchored = pattern.starts_with('/') || pattern.contains('/');
    let clean = pattern.trim_start_matches('/');
    let regex = match compile_glob_regex(clean) {
        Ok(re) => re,
        Err(err) => {
            tracing::warn!(
                code = "WKS-039",
                pattern = %clean,
                error = %err,
                "Failed to compile .gitignore pattern"
            );
            return None;
        }
    };
    Some(GitignoreRule {
        negated,
        dir_only,
        anchored,
        regex,
    })
}

fn is_ignored_by_scopes(
    scopes: &[GitignoreScope],
    rel_path: &str,
    basename: &str,
    is_dir: bool,
) -> bool {
    let mut ignored = false;
    for scope in scopes {
        let local_rel = if scope.base_rel.is_empty() {
            rel_path
        } else if let Some(rest) = rel_path
            .strip_prefix(&scope.base_rel)
            .and_then(|r| r.strip_prefix('/'))
        {
            rest
        } else {
            continue;
        };

        for rule in &scope.rules {
            if rule.dir_only && !is_dir {
                continue;
            }
            let matched = if rule.anchored {
                rule.regex.is_match(local_rel)
            } else {
                rule.regex.is_match(basename) || rule.regex.is_match(local_rel)
            };
            if matched {
                ignored = !rule.negated;
            }
        }
    }
    ignored
}
