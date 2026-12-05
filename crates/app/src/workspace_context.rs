//! 职责：索引工作区提及，读取文件/目录/差异上下文，并加载祖先与路径规则。
//! 边界与依赖：复用 WorkspaceDirectory 的句柄相对文件访问与 WorkspaceHost Git 接口。
//! 核心不变量：不跟随链接或越过绑定目录；候选和上下文均有显式容量边界，规则读取失败向调用者报告。
use std::collections::{BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};

use core::guard::workspace_files::{protected, WorkspaceDirectory, WorkspaceFileContent};
use glob::{MatchOptions, Pattern};
use kernel::{AppError, AppResult, MentionTarget, StructuredDiff, WorkspaceMentionIndex};

use crate::AppContext;

const MAX_INDEX: usize = 10_000;
const MAX_CONTEXT: usize = 32 * 1024;
const EXCLUDED_DIRS: &[&str] = &["node_modules", "target", ".worktrees", ".cache", ".next"];

fn directory(root: &Path, managed: bool) -> AppResult<WorkspaceDirectory> {
    WorkspaceDirectory::open(root, managed)
}

fn relative(root: &Path, raw: &str) -> AppResult<Option<PathBuf>> {
    let path = Path::new(raw);
    let path = if path.is_absolute() {
        let Ok(path) = path.strip_prefix(root) else {
            return Ok(None);
        };
        path
    } else {
        path
    };
    let path: PathBuf = path
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::InvalidInput(
            "Context paths must stay inside the workspace".into(),
        ));
    }
    if let Some(reason) = protected(&path) {
        return Err(AppError::InvalidInput(reason));
    }
    Ok(Some(path))
}

fn index(root: &Path, managed: bool, start: Option<&str>) -> AppResult<WorkspaceMentionIndex> {
    let mut pending = VecDeque::from([start.unwrap_or("").to_owned()]);
    let mut targets = Vec::new();
    let mut visited = 0;
    while let Some(path) = pending.pop_front() {
        let scanned =
            directory(root, managed)?.entries_limited(Some(&path), &[], MAX_INDEX - visited)?;
        visited += scanned.visited;
        for entry in scanned.entries {
            if entry.is_dir && EXCLUDED_DIRS.contains(&entry.name.as_str()) {
                continue;
            }
            if entry.is_dir {
                pending.push_back(entry.rel_path.clone());
                targets.push(MentionTarget::Folder {
                    path: entry.rel_path,
                });
            } else {
                targets.push(MentionTarget::File {
                    path: entry.rel_path,
                });
            }
        }
        if scanned.truncated {
            return Ok(WorkspaceMentionIndex {
                targets,
                truncated: true,
            });
        }
    }
    Ok(WorkspaceMentionIndex {
        targets,
        truncated: false,
    })
}

fn read_optional(root: &Path, managed: bool, rel: &Path) -> AppResult<Option<String>> {
    match std::fs::symlink_metadata(root.join(rel)) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    }
    let name = rel
        .to_str()
        .ok_or_else(|| AppError::InvalidInput("Non-UTF-8 context path".into()))?;
    let file = directory(root, managed)?.file(name)?.read()?;
    if file.is_binary || file.truncated || file.content.len() > MAX_CONTEXT {
        return Err(AppError::InvalidInput(format!(
            "Context instructions must be UTF-8 text up to 32 KiB: {name}"
        )));
    }
    Ok(Some(file.content))
}

// A deliberately small documented frontmatter grammar: globs/paths accept a comma-separated
// scalar, a JSON string array, or YAML dash-list. Other metadata is left uninterpreted.
fn rule_body(text: &str) -> AppResult<(Vec<Pattern>, &str)> {
    let Some(front) = text.strip_prefix("---\n") else {
        return Ok((Vec::new(), text));
    };
    let (head, body) = front
        .split_once("\n---")
        .ok_or_else(|| AppError::InvalidInput("Unclosed rule frontmatter".into()))?;
    let mut raw = Vec::new();
    let mut list = false;
    for line in head.lines() {
        let line = line.trim();
        if let Some(value) = line
            .strip_prefix("globs:")
            .or_else(|| line.strip_prefix("paths:"))
        {
            let value = value.trim();
            list = value.is_empty();
            if value.starts_with('[') {
                raw.extend(serde_json::from_str::<Vec<String>>(value).map_err(|err| {
                    AppError::InvalidInput(format!("Invalid rule glob list: {err}"))
                })?);
            } else if !value.is_empty() {
                raw.extend(
                    value
                        .split(',')
                        .map(|s| s.trim().trim_matches(['\'', '"']).to_owned()),
                );
            }
        } else if list && line.starts_with('-') {
            raw.push(
                line.trim_start_matches('-')
                    .trim()
                    .trim_matches(['\'', '"'])
                    .to_owned(),
            );
        } else if !line.is_empty() {
            list = false;
        }
    }
    let patterns = raw
        .into_iter()
        .map(|s| {
            Pattern::new(&s)
                .map_err(|err| AppError::InvalidInput(format!("Invalid context glob {s}: {err}")))
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok((patterns, body.trim_start_matches(['\r', '\n'])))
}

pub(crate) fn rules_for_paths(root: &Path, managed: bool, paths: &[String]) -> AppResult<String> {
    let mut files = Vec::new();
    let mut ancestors = BTreeSet::new();
    for raw in paths {
        let path = match relative(root, raw) {
            Ok(Some(path)) => path,
            Ok(None) => continue,
            Err(err) => {
                tracing::debug!(module = "WKS", error = %err, "Ignoring an ineligible context-file candidate");
                continue;
            }
        };
        for parent in path.parent().into_iter().flat_map(Path::ancestors) {
            ancestors.insert(parent.join("AGENTS.md"));
        }
        files.push(path);
    }
    if files.is_empty() {
        return Ok(String::new());
    }
    let mut text = String::new();
    for rule in ancestors {
        if let Some(body) = read_optional(root, managed, &rule)? {
            append_rule(&mut text, &rule, &body)?;
        }
    }
    let rules_dir = root.join(".noexp/rules");
    match std::fs::symlink_metadata(&rules_dir) {
        Ok(_) => {
            let scanned =
                directory(root, managed)?.entries_limited(Some(".noexp/rules"), &[], MAX_INDEX)?;
            if scanned.truncated {
                return Err(AppError::InvalidInput(
                    "Workspace rule scan reached the 10000-entry limit".into(),
                ));
            }
            for entry in scanned.entries {
                if entry.is_dir || !entry.name.ends_with(".md") {
                    continue;
                }
                let Some(rule) = read_optional(root, managed, Path::new(&entry.rel_path))? else {
                    continue;
                };
                let (patterns, body) = rule_body(&rule)?;
                let options = MatchOptions {
                    case_sensitive: true,
                    require_literal_separator: true,
                    require_literal_leading_dot: false,
                };
                if patterns.is_empty()
                    || files
                        .iter()
                        .any(|path| patterns.iter().any(|p| p.matches_path_with(path, options)))
                {
                    append_rule(&mut text, Path::new(&entry.rel_path), body)?;
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    Ok(text)
}

fn append_rule(text: &mut String, path: &Path, body: &str) -> AppResult<()> {
    let block = format!("{}:\n{body}", path.display());
    let separator = if text.is_empty() { "" } else { "\n\n" };
    if text.len() + separator.len() + block.len() > MAX_CONTEXT {
        return Err(AppError::InvalidInput(
            "Matching workspace instructions exceed 32 KiB".into(),
        ));
    }
    text.push_str(separator);
    text.push_str(&block);
    Ok(())
}

enum MentionSource {
    File(String),
    Folder(String),
    Diff(StructuredDiff),
}

impl AppContext {
    pub(crate) async fn list_workspace_mentions(
        &self,
        id: &str,
    ) -> AppResult<WorkspaceMentionIndex> {
        let conv = self.store.get_conversation(id)?;
        if conv.workspace_root.is_none() {
            return Ok(WorkspaceMentionIndex {
                targets: Vec::new(),
                truncated: false,
            });
        }
        let root = PathBuf::from(Self::active_workspace_dir(&conv)?);
        tokio::task::spawn_blocking(move || index(&root, conv.worktree_path.is_some(), None))
            .await
            .map_err(|err| AppError::Internal(format!("Workspace indexing failed: {err}")))?
    }

    pub(crate) async fn read_workspace_mention(
        &self,
        id: &str,
        target: MentionTarget,
    ) -> AppResult<WorkspaceFileContent> {
        let conv = self.store.get_conversation(id)?;
        let root = Self::active_workspace_dir(&conv)?;
        let managed = conv.worktree_path.is_some();
        let source = match target {
            MentionTarget::File { path } => MentionSource::File(path),
            MentionTarget::Folder { path } => MentionSource::Folder(path),
            MentionTarget::Diff => MentionSource::Diff(
                self.require_workspace_host()?
                    .structured_diff(&root, None, None, "workspace")
                    .await?,
            ),
            MentionTarget::Role { .. }
            | MentionTarget::Skill { .. }
            | MentionTarget::McpTool { .. } => {
                return Err(AppError::InvalidInput(
                    "This mention is not workspace content".into(),
                ));
            }
        };
        tokio::task::spawn_blocking(move || read_mention(&root, managed, source))
            .await
            .map_err(|err| AppError::Internal(format!("Workspace context reading failed: {err}")))?
    }
}

fn read_mention(
    root: &str,
    managed: bool,
    source: MentionSource,
) -> AppResult<WorkspaceFileContent> {
    let (name, mut text, paths) = match source {
        MentionSource::File(path) => {
            let file = directory(Path::new(&root), managed)?.file(&path)?.read()?;
            if file.is_binary || file.truncated {
                return Err(AppError::InvalidInput(format!(
                    "Cannot attach binary or truncated file: {path}"
                )));
            }
            (path.clone(), file.content, vec![path])
        }
        MentionSource::Folder(path) => {
            let listed = index(Path::new(&root), managed, Some(&path))?;
            if listed.truncated {
                return Err(AppError::InvalidInput(
                    "Folder scan reached the 10000-entry limit; choose a smaller folder".into(),
                ));
            }
            let mut names = Vec::new();
            let mut paths = Vec::new();
            for target in listed.targets {
                match target {
                    MentionTarget::File { path } => {
                        names.push(path.clone());
                        paths.push(path);
                    }
                    MentionTarget::Folder { path } => names.push(format!("{path}/")),
                    _ => unreachable!("workspace index has files and folders only"),
                }
            }
            (format!("{path}/"), names.join("\n"), paths)
        }
        MentionSource::Diff(diff) => {
            if !diff.is_git_repo {
                return Err(AppError::InvalidInput(
                    "The workspace is not a Git repository".into(),
                ));
            }
            let mut text = String::new();
            if let Some(base_ref) = diff.base_ref {
                text.push_str(&format!("Git base revision: {base_ref}\n"));
            }
            if let Some(notice) = diff.notice {
                text.push_str(&format!("{notice}\n"));
            }
            let mut paths = Vec::new();
            for file in diff.files {
                relative(Path::new(&root), &file.path)?;
                text.push_str(&format!("diff: {} ({})\n", file.path, file.status));
                for hunk in file.hunks {
                    text.push_str(&format!("{}\n", hunk.header));
                    for line in hunk.lines {
                        text.push_str(&format!("{} {}\n", line.kind, line.text));
                    }
                }
                paths.push(file.path);
            }
            ("workspace.diff".to_owned(), text, paths)
        }
    };
    let rules = rules_for_paths(Path::new(&root), managed, &paths)?;
    if !rules.is_empty() {
        text.push_str(&format!("\n\n[Workspace instructions]\n{rules}"));
    }
    if text.len() > MAX_CONTEXT {
        return Err(AppError::InvalidInput(
            "Selected context exceeds 32 KiB; choose a smaller file or folder".into(),
        ));
    }
    Ok(WorkspaceFileContent {
        rel_path: name,
        size_bytes: text.len() as u64,
        content: text,
        is_binary: false,
        truncated: false,
        revision: None,
    })
}
