//! Pure-Rust `.gitignore`-respecting workspace search tools (`workspace_glob`, `workspace_grep`)
//! (Card 3.5 / M19 / R13, Layer 1).
//!
//! Strictly obeys Rule 2 (ZERO subprocess spawning) and Rule 3 (`CORE_LAYER_ORDER = 1`):
//! imports only `crate::guard`, sibling `crate::tools::workspace_tools`, `kernel`, `regex`,
//! `serde`/`serde_json`, and `std`.
//!
//! Security & ledger invariants:
//! - Always skips `.git/` and `.worktrees/`.
//! - Every visited directory and candidate file passes `resolve_sandboxed_path` + `check_sensitive_path`
//!   (`GRD-030` / `GRD-031`), blocking path traversal, escaping symlinks, `.env*`, keys, and `.ssh`.
//! - Read-only (`WorkspaceAction::ReadFile`), permitted in all modes including `PermissionMode::Plan`.
//! - Never marks files read in `RunGroundingLedger`.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::context::stored_output::clip_chars;
use crate::guard::grounding::normalize_rel_string;
use crate::guard::workspace_files::WorkspaceDirectory;
use crate::guard::workspace_sandbox::check_sensitive_path;
use crate::guard::{
    evaluate_workspace_action, resolve_sandboxed_path, PermissionVerdict, WorkspaceAction,
};
use crate::tools::workspace_tools::{
    offload_if_oversized, record_workspace_trace, WorkspaceToolContext,
};
use kernel::{AppError, AppResult, ErrorClass, DEFAULT_STORED_OUTPUT_INLINE_CHARS};

pub const WORKSPACE_GLOB_TOOL_NAME: &str = "workspace_glob";
pub const WORKSPACE_GREP_TOOL_NAME: &str = "workspace_grep";

pub const DEFAULT_GLOB_MAX_RESULTS: usize = 200;
pub const MAX_GLOB_RESULTS: usize = 500;
pub const DEFAULT_GREP_MAX_MATCHES: usize = 100;
pub const MAX_GREP_MATCHES: usize = 500;
pub const MAX_GREP_CONTEXT_LINES: usize = 5;

const MAX_REGEX_PATTERN_CHARS: usize = 4_096;
/// Bounded NFA & DFA sizes prevent ReDoS / pathological compiled-automaton blowup (R13c).
const MAX_REGEX_NFA_SIZE_BYTES: usize = 512 * 1024;
const MAX_REGEX_DFA_SIZE_BYTES: usize = 512 * 1024;
const MAX_WALK_FILES: usize = 50_000;
const MAX_BRACE_EXPANSIONS: usize = 32;
const MAX_INLINE_LINE_CHARS: usize = 300;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceGlobArgs {
    pub pattern: String,
    #[serde(default)]
    pub base_dir: Option<String>,
    #[serde(default)]
    pub max_results: Option<usize>,
    #[serde(default)]
    pub include_hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceGlobOutput {
    pub files: Vec<String>,
    pub total_matched: usize,
    pub truncated: bool,
    pub stored_output_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceGrepArgs {
    pub pattern: String,
    #[serde(default)]
    pub base_dir: Option<String>,
    #[serde(default)]
    pub glob: Option<String>,
    #[serde(default)]
    pub fixed_strings: bool,
    #[serde(default)]
    pub case_insensitive: bool,
    #[serde(default)]
    pub context_lines: Option<usize>,
    #[serde(default)]
    pub max_matches: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceGrepMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
    pub before: Vec<String>,
    pub after: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceGrepOutput {
    pub matches: Vec<WorkspaceGrepMatch>,
    pub truncated: bool,
    pub stored_output_id: Option<String>,
}

pub fn workspace_glob_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "pattern": {
                "type": "string",
                "description": "Glob pattern relative to the workspace or base_dir (e.g. '**/*.rs', 'src/**/*.{ts,tsx}')."
            },
            "base_dir": {
                "type": "string",
                "description": "Optional relative directory inside the bound workspace to scope the search."
            },
            "max_results": {
                "type": "integer",
                "minimum": 1,
                "maximum": 500,
                "description": "Maximum number of file paths to return (default 200, cap 500)."
            },
            "include_hidden": {
                "type": "boolean",
                "description": "Whether to include dot-prefixed files/directories (default false; .git, .worktrees, and sensitive secret files are always excluded)."
            }
        },
        "required": ["pattern"],
        "additionalProperties": false
    })
}

pub fn workspace_grep_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "pattern": {
                "type": "string",
                "description": "Regular expression (or literal string when fixed_strings=true) to search for."
            },
            "base_dir": {
                "type": "string",
                "description": "Optional relative directory inside the bound workspace to scope the search."
            },
            "glob": {
                "type": "string",
                "description": "Optional file filter glob (e.g. '*.rs', 'src/**/*.ts')."
            },
            "fixed_strings": {
                "type": "boolean",
                "description": "Treat pattern as a literal substring instead of a regex (default false)."
            },
            "case_insensitive": {
                "type": "boolean",
                "description": "Perform case-insensitive matching (default false)."
            },
            "context_lines": {
                "type": "integer",
                "minimum": 0,
                "maximum": 5,
                "description": "Number of context lines before and after each match (0..=5, default 0)."
            },
            "max_matches": {
                "type": "integer",
                "minimum": 1,
                "maximum": 500,
                "description": "Maximum number of matching lines to return (default 100, cap 500)."
            }
        },
        "required": ["pattern"],
        "additionalProperties": false
    })
}

pub fn execute_workspace_glob(
    ctx: &WorkspaceToolContext<'_>,
    args: WorkspaceGlobArgs,
) -> AppResult<WorkspaceGlobOutput> {
    let raw_pattern = args.pattern.trim();
    if raw_pattern.is_empty() {
        return Err(AppError::InvalidInput(
            "workspace_glob pattern cannot be empty".to_string(),
        ));
    }
    reject_unsafe_pattern_path(raw_pattern)?;
    let glob_re = compile_glob_regex(raw_pattern)?;

    let (canonical_root, start_dir, base_rel) =
        resolve_search_base_dir(ctx, args.base_dir.as_deref())?;
    let max_results = match args.max_results {
        Some(n) => n,
        None => DEFAULT_GLOB_MAX_RESULTS,
    }
    .clamp(1, MAX_GLOB_RESULTS);

    let directory = WorkspaceDirectory::open(ctx.workspace_root, true)?;
    let candidates = walk_workspace_files(
        &directory,
        ctx.workspace_root,
        &canonical_root,
        &start_dir,
        args.include_hidden,
    )?;

    let mut matched: Vec<(String, u128)> = Vec::new();
    for cand in candidates {
        let rel_for_pattern = strip_base_prefix(&cand.rel_path, &base_rel);
        if glob_re.is_match(rel_for_pattern) {
            matched.push((cand.rel_path, cand.mtime_nanos));
        }
    }

    // Sort by mtime descending, deterministic tie-breaker by path ascending.
    matched.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total_matched = matched.len();
    let mut truncated = total_matched > max_results;
    let selected: Vec<String> = matched
        .into_iter()
        .take(max_results)
        .map(|(path, _)| path)
        .collect();

    let full_listing = selected.join("\n");
    let mut stored_output_id = None;
    let files = if full_listing.chars().count() > DEFAULT_STORED_OUTPUT_INLINE_CHARS {
        let (_preview, did_truncate, ref_id) =
            offload_if_oversized(ctx, WORKSPACE_GLOB_TOOL_NAME, &full_listing)?;
        truncated = truncated || did_truncate;
        stored_output_id = ref_id;
        trim_files_to_budget(&selected, DEFAULT_STORED_OUTPUT_INLINE_CHARS)
    } else {
        selected
    };

    record_workspace_trace(
        ctx,
        WORKSPACE_GLOB_TOOL_NAME,
        None,
        format!(
            "pattern={} matched={} returned={} truncated={truncated}",
            raw_pattern,
            total_matched,
            files.len()
        ),
    );

    Ok(WorkspaceGlobOutput {
        files,
        total_matched,
        truncated,
        stored_output_id,
    })
}

pub fn execute_workspace_grep(
    ctx: &WorkspaceToolContext<'_>,
    args: WorkspaceGrepArgs,
) -> AppResult<WorkspaceGrepOutput> {
    if args.pattern.is_empty() {
        return Err(AppError::InvalidInput(
            "workspace_grep pattern cannot be empty".to_string(),
        ));
    }
    if args.pattern.chars().count() > MAX_REGEX_PATTERN_CHARS {
        return Err(AppError::InvalidInput(format!(
            "workspace_grep pattern exceeds maximum length of {MAX_REGEX_PATTERN_CHARS} characters"
        )));
    }

    let regex_src = if args.fixed_strings {
        regex::escape(&args.pattern)
    } else {
        args.pattern.clone()
    };
    let pattern_re = RegexBuilder::new(&regex_src)
        .case_insensitive(args.case_insensitive)
        .size_limit(MAX_REGEX_NFA_SIZE_BYTES)
        .dfa_size_limit(MAX_REGEX_DFA_SIZE_BYTES)
        .build()
        .map_err(|err| {
            AppError::coded(
                "WKS-022",
                ErrorClass::UserFixable,
                format!("Invalid or too-complex workspace_grep regex: {err}"),
            )
        })?;

    let file_glob_filter = match args
        .glob
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            reject_unsafe_pattern_path(raw)?;
            let match_basename = !raw.contains('/') && !raw.contains('\\');
            Some((compile_glob_regex(raw)?, match_basename))
        }
        None => None,
    };

    let (canonical_root, start_dir, base_rel) =
        resolve_search_base_dir(ctx, args.base_dir.as_deref())?;
    let context_lines = match args.context_lines {
        Some(n) => n,
        None => 0,
    }
    .min(MAX_GREP_CONTEXT_LINES);
    let max_matches = match args.max_matches {
        Some(n) => n,
        None => DEFAULT_GREP_MAX_MATCHES,
    }
    .clamp(1, MAX_GREP_MATCHES);

    let directory = WorkspaceDirectory::open(ctx.workspace_root, true)?;
    let mut candidates = walk_workspace_files(
        &directory,
        ctx.workspace_root,
        &canonical_root,
        &start_dir,
        false,
    )?;
    candidates.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

    let mut all_matches: Vec<WorkspaceGrepMatch> = Vec::new();
    let mut truncated = false;

    'files: for cand in candidates {
        if let Some((ref glob_re, match_basename)) = file_glob_filter {
            let rel_for_filter = strip_base_prefix(&cand.rel_path, &base_rel);
            let matched_file = if match_basename {
                let basename = match Path::new(rel_for_filter)
                    .file_name()
                    .and_then(|n| n.to_str())
                {
                    Some(name) => name,
                    None => rel_for_filter,
                };
                glob_re.is_match(basename) || glob_re.is_match(rel_for_filter)
            } else {
                glob_re.is_match(rel_for_filter)
            };
            if !matched_file {
                continue;
            }
        }

        let Some(text) = directory.discover_text(Path::new(&cand.rel_path))? else {
            continue;
        };

        let lines: Vec<&str> = text.lines().collect();
        for (idx, line_text) in lines.iter().enumerate() {
            if !pattern_re.is_match(line_text) {
                continue;
            }
            if all_matches.len() >= max_matches {
                truncated = true;
                break 'files;
            }
            let before_start = idx.saturating_sub(context_lines);
            let before = lines[before_start..idx]
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            let after_end = idx
                .saturating_add(1)
                .saturating_add(context_lines)
                .min(lines.len());
            let after = lines[idx + 1..after_end]
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            all_matches.push(WorkspaceGrepMatch {
                path: cand.rel_path.clone(),
                line: idx + 1,
                text: (*line_text).to_string(),
                before,
                after,
            });
        }
    }

    let serialized_full = serde_json::to_string(&all_matches).map_err(AppError::from)?;
    let mut stored_output_id = None;
    let matches = if serialized_full.chars().count() > DEFAULT_STORED_OUTPUT_INLINE_CHARS {
        let (_preview, did_truncate, ref_id) =
            offload_if_oversized(ctx, WORKSPACE_GREP_TOOL_NAME, &serialized_full)?;
        truncated = truncated || did_truncate;
        stored_output_id = ref_id;
        trim_matches_to_budget(&all_matches, DEFAULT_STORED_OUTPUT_INLINE_CHARS)
    } else {
        all_matches
    };

    record_workspace_trace(
        ctx,
        WORKSPACE_GREP_TOOL_NAME,
        None,
        format!(
            "matches={} truncated={truncated} offloaded={}",
            matches.len(),
            stored_output_id.is_some()
        ),
    );

    Ok(WorkspaceGrepOutput {
        matches,
        truncated,
        stored_output_id,
    })
}

struct WalkedFile {
    rel_path: String,
    mtime_nanos: u128,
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

fn is_reserved_internal_dir(name: &str) -> bool {
    name == ".git" || name == ".worktrees"
}

fn reject_unsafe_pattern_path(raw: &str) -> AppResult<()> {
    let norm = kernel::normalize_path_separators(raw.trim());
    if norm.starts_with('/') {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            format!("Search pattern '{raw}' cannot be an absolute path"),
        ));
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            format!("Search pattern '{raw}' cannot contain a drive prefix"),
        ));
    }
    if norm.split('/').any(|seg| seg == "..") {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            format!("Search pattern '{raw}' cannot contain parent-directory traversal ('..')"),
        ));
    }
    Ok(())
}

fn resolve_search_base_dir(
    ctx: &WorkspaceToolContext<'_>,
    base_dir: Option<&str>,
) -> AppResult<(PathBuf, PathBuf, String)> {
    let canonical_root = fs::canonicalize(ctx.workspace_root).map_err(|err| {
        AppError::InvalidInput(format!(
            "Failed to canonicalize workspace root '{}': {err}",
            ctx.workspace_root.display()
        ))
    })?;

    let raw_target = match base_dir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sub) => PathBuf::from(sub),
        None => PathBuf::from("."),
    };

    // Enforce ReadFile verdict (always Allow in Plan/Supervised/AutoEdit/Auto; Deny GRD-030/031 on escape/secret).
    let session_prefixes = ctx.ask_gate.session_allowed_prefixes(ctx.conversation_id);
    if let PermissionVerdict::Deny { code, reason, .. } = evaluate_workspace_action(
        ctx.workspace_root,
        ctx.permission_mode,
        ctx.config,
        &session_prefixes,
        WorkspaceAction::ReadFile { path: &raw_target },
    ) {
        return Err(AppError::coded(code, ErrorClass::UserFixable, reason));
    }

    let resolved = resolve_sandboxed_path(ctx.workspace_root, &raw_target, false)?;
    let rel = match resolved.strip_prefix(&canonical_root) {
        Ok(r) => r,
        Err(_) => &resolved,
    };
    for comp in rel.components() {
        if let Component::Normal(part) = comp {
            let name = part.to_string_lossy();
            if is_reserved_internal_dir(&name) {
                return Err(AppError::coded(
                    "GRD-031",
                    ErrorClass::UserFixable,
                    format!(
                        "Fixed safety baseline blocks searching inside reserved directory '{}'",
                        rel.display()
                    ),
                ));
            }
        }
    }
    if let Some(reason) = check_sensitive_path(rel, false) {
        return Err(AppError::coded("GRD-031", ErrorClass::UserFixable, reason));
    }

    let meta = fs::metadata(&resolved).map_err(|err| {
        AppError::InvalidInput(format!(
            "Search base_dir '{}' does not exist or cannot be read: {err}",
            raw_target.display()
        ))
    })?;
    if !meta.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Search base_dir '{}' is not a directory",
            raw_target.display()
        )));
    }

    let base_rel = normalize_rel_string(&rel.to_string_lossy());
    Ok((canonical_root, resolved, base_rel))
}

fn strip_base_prefix<'a>(rel_path: &'a str, base_rel: &str) -> &'a str {
    if base_rel.is_empty() {
        return rel_path;
    }
    match rel_path
        .strip_prefix(base_rel)
        .and_then(|rest| rest.strip_prefix('/'))
    {
        Some(stripped) => stripped,
        None => rel_path,
    }
}

fn walk_workspace_files(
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

fn expand_glob_braces(pattern: &str) -> Vec<String> {
    let Some(open) = pattern.find('{') else {
        return vec![pattern.to_string()];
    };
    let Some(rel_close) = pattern[open + 1..].find('}') else {
        return vec![pattern.to_string()];
    };
    let close = open + 1 + rel_close;
    let prefix = &pattern[..open];
    let inner = &pattern[open + 1..close];
    let suffix = &pattern[close + 1..];

    let mut out = Vec::new();
    for alt in inner.split(',') {
        let candidate = format!("{prefix}{alt}{suffix}");
        for expanded in expand_glob_braces(&candidate) {
            if out.len() >= MAX_BRACE_EXPANSIONS {
                return out;
            }
            out.push(expanded);
        }
    }
    out
}

fn glob_branch_to_regex(glob: &str) -> String {
    let chars: Vec<char> = glob.chars().collect();
    let mut re = String::with_capacity(glob.len() * 2);
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    if i + 2 < chars.len() && chars[i + 2] == '/' {
                        re.push_str("(?:.*/)?");
                        i += 3;
                    } else {
                        re.push_str(".*");
                        i += 2;
                    }
                } else {
                    re.push_str("[^/]*");
                    i += 1;
                }
            }
            '?' => {
                re.push_str("[^/]");
                i += 1;
            }
            '[' => {
                if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == ']') {
                    let end = i + 1 + rel_end;
                    re.push('[');
                    let mut j = i + 1;
                    if j < end && (chars[j] == '!' || chars[j] == '^') {
                        re.push('^');
                        j += 1;
                    }
                    while j < end {
                        if chars[j] == '\\' {
                            re.push_str("\\\\");
                        } else {
                            re.push(chars[j]);
                        }
                        j += 1;
                    }
                    re.push(']');
                    i = end + 1;
                } else {
                    re.push_str("\\[");
                    i += 1;
                }
            }
            c if ".+()|^$\\{}".contains(c) => {
                re.push('\\');
                re.push(c);
                i += 1;
            }
            c => {
                re.push(c);
                i += 1;
            }
        }
    }
    re
}

pub(crate) fn compile_glob_regex(raw_glob: &str) -> AppResult<Regex> {
    let clean = kernel::normalize_path_separators(raw_glob.trim());
    let stripped = clean.trim_start_matches("./");
    let branches = expand_glob_braces(stripped);
    let body = if branches.len() == 1 {
        glob_branch_to_regex(&branches[0])
    } else {
        let joined = branches
            .iter()
            .map(|b| glob_branch_to_regex(b))
            .collect::<Vec<_>>()
            .join("|");
        format!("(?:{joined})")
    };
    let anchored = format!("^{body}$");
    RegexBuilder::new(&anchored)
        .size_limit(MAX_REGEX_NFA_SIZE_BYTES)
        .dfa_size_limit(MAX_REGEX_DFA_SIZE_BYTES)
        .build()
        .map_err(|err| AppError::InvalidInput(format!("Invalid glob pattern '{raw_glob}': {err}")))
}

fn trim_files_to_budget(files: &[String], budget_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut used = 0usize;
    for path in files {
        let len = path.chars().count() + 1;
        if !out.is_empty() && used + len > budget_chars {
            break;
        }
        out.push(path.clone());
        used += len;
    }
    out
}

fn trim_matches_to_budget(
    matches: &[WorkspaceGrepMatch],
    budget_chars: usize,
) -> Vec<WorkspaceGrepMatch> {
    let mut out = Vec::new();
    let mut used = 0usize;
    for item in matches {
        let clipped = WorkspaceGrepMatch {
            path: item.path.clone(),
            line: item.line,
            text: clip_chars(&item.text, MAX_INLINE_LINE_CHARS, "..."),
            before: item
                .before
                .iter()
                .map(|s| clip_chars(s, MAX_INLINE_LINE_CHARS, "..."))
                .collect(),
            after: item
                .after
                .iter()
                .map(|s| clip_chars(s, MAX_INLINE_LINE_CHARS, "..."))
                .collect(),
        };
        let approx_len = clipped.path.len()
            + clipped.text.len()
            + clipped.before.iter().map(String::len).sum::<usize>()
            + clipped.after.iter().map(String::len).sum::<usize>()
            + 48;
        if !out.is_empty() && used + approx_len > budget_chars {
            break;
        }
        out.push(clipped);
        used += approx_len;
    }
    out
}
