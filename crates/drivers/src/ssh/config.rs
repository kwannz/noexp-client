use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult, ErrorClass, SshConfigAlias};

const MAX_INCLUDE_DEPTH: usize = 4;

/// Validates an OpenSSH config alias before persisting or passing to `ssh -- <alias>` (S-06 / 6.8).
pub fn validate_ssh_alias(alias: &str) -> AppResult<()> {
    let trimmed = alias.trim();
    if trimmed.is_empty() {
        return Err(AppError::coded(
            "SSH-001",
            ErrorClass::UserFixable,
            "SSH host alias cannot be empty",
        ));
    }
    if trimmed.starts_with('-') {
        return Err(AppError::coded(
            "SSH-002",
            ErrorClass::UserFixable,
            format!("SSH host alias '{trimmed}' must not start with '-'"),
        ));
    }
    if trimmed.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '*' | '?' | '!' | ';' | '|' | '&' | '$' | '`' | '<' | '>' | '(' | ')' | '\'' | '"')
    }) {
        return Err(AppError::coded(
            "SSH-002",
            ErrorClass::UserFixable,
            format!("SSH host alias '{trimmed}' contains forbidden characters"),
        ));
    }
    Ok(())
}

/// Resolves the user's default `~/.ssh/config` path.
pub fn default_ssh_config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME")
        .ok()
        .or_else(|| std::env::var("USERPROFILE").ok())?;
    let trimmed = home.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed).join(".ssh").join("config"))
}

/// Parses an OpenSSH config file (following non-wildcard `Include` directives up to depth 4)
/// and returns all concrete `Host` aliases with their resolved `HostName`, `User`, and `Port`.
pub fn parse_ssh_config_file(path: &Path) -> AppResult<Vec<SshConfigAlias>> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    let mut seen_aliases = HashSet::new();
    parse_recursive(path, 0, &mut visited, &mut seen_aliases, &mut out)?;
    Ok(out)
}

fn parse_recursive(
    path: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    seen_aliases: &mut HashSet<String>,
    out: &mut Vec<SshConfigAlias>,
) -> AppResult<()> {
    if depth > MAX_INCLUDE_DEPTH || !path.exists() {
        return Ok(());
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(canonical) {
        return Ok(());
    }

    let raw = fs::read_to_string(path).map_err(|err| {
        AppError::coded(
            "SSH-003",
            ErrorClass::UserFixable,
            format!("Failed to read OpenSSH config '{}'", path.display()),
        )
        .with_cause(err.to_string())
    })?;

    let ssh_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut current_indices: Vec<usize> = Vec::new();
    let mut in_match_block = false;

    for raw_line in raw.lines() {
        let line = strip_inline_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((keyword, value)) = split_keyword_value(line) else {
            continue;
        };
        let key_lower = keyword.to_ascii_lowercase();
        match key_lower.as_str() {
            "include" => {
                for pattern in value.split_whitespace() {
                    for inc_path in resolve_include_targets(ssh_dir, pattern) {
                        parse_recursive(&inc_path, depth + 1, visited, seen_aliases, out)?;
                    }
                }
            }
            "match" => {
                in_match_block = true;
                current_indices.clear();
            }
            "host" => {
                in_match_block = false;
                current_indices.clear();
                for token in value.split_whitespace() {
                    let clean = token.trim_matches('"').trim_matches('\'');
                    if clean.is_empty()
                        || clean.starts_with('!')
                        || clean.contains('*')
                        || clean.contains('?')
                        || validate_ssh_alias(clean).is_err()
                    {
                        continue;
                    }
                    if let Some(existing_idx) = out.iter().position(|item| item.alias == clean) {
                        current_indices.push(existing_idx);
                    } else if seen_aliases.insert(clean.to_string()) {
                        let idx = out.len();
                        out.push(SshConfigAlias {
                            alias: clean.to_string(),
                            host_name: None,
                            user: None,
                            port: None,
                        });
                        current_indices.push(idx);
                    }
                }
            }
            "hostname" if !in_match_block => {
                let val = value.trim_matches('"').trim_matches('\'').to_string();
                if !val.is_empty() {
                    for &idx in &current_indices {
                        if out[idx].host_name.is_none() {
                            out[idx].host_name = Some(val.clone());
                        }
                    }
                }
            }
            "user" if !in_match_block => {
                let val = value.trim_matches('"').trim_matches('\'').to_string();
                if !val.is_empty() {
                    for &idx in &current_indices {
                        if out[idx].user.is_none() {
                            out[idx].user = Some(val.clone());
                        }
                    }
                }
            }
            "port" if !in_match_block => {
                if let Ok(port) = value.trim().parse::<u16>() {
                    for &idx in &current_indices {
                        if out[idx].port.is_none() {
                            out[idx].port = Some(port);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    Ok(())
}

fn strip_inline_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return &line[..idx];
        }
    }
    line
}

fn split_keyword_value(line: &str) -> Option<(&str, &str)> {
    let split_pos = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..split_pos].trim();
    let rest = line[split_pos..].trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    if key.is_empty() || rest.is_empty() {
        return None;
    }
    Some((key, rest.trim()))
}

fn resolve_include_targets(ssh_dir: &Path, raw_pattern: &str) -> Vec<PathBuf> {
    let expanded = if let Some(rest) = raw_pattern.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            PathBuf::from(home).join(rest)
        } else {
            ssh_dir.join(raw_pattern)
        }
    } else {
        let p = PathBuf::from(raw_pattern);
        if p.is_absolute() {
            p
        } else {
            ssh_dir.join(p)
        }
    };

    // Support simple `dir/*.conf` or `dir/*` globs commonly used in `~/.ssh/config.d/*`.
    let Some(file_name) = expanded.file_name().and_then(|s| s.to_str()) else {
        return vec![expanded];
    };
    if !file_name.contains('*') {
        return vec![expanded];
    }

    let Some(parent) = expanded.parent() else {
        return Vec::new();
    };
    let (prefix, suffix) = file_name.split_once('*').unwrap_or(("", ""));
    let Ok(read_dir) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut matched = Vec::new();
    for entry in read_dir.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
            if name.starts_with(prefix) && name.ends_with(suffix) {
                matched.push(p);
            }
        }
    }
    matched.sort();
    matched
}
