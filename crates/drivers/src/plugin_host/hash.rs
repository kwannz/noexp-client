//! Pure, safe-Rust FIPS 180-4 SHA-256 hashing, manifest/entry tamper detection (Section 6.9 #2 / M15),
//! `(size, mtime)`-gated `spawn_blocking` integrity checks, and untrusted plugin tool description
//! sanitization (Section 6.4 L400).

use std::path::Path;
use std::time::SystemTime;

use kernel::{AppError, AppResult, ErrorClass, PluginManifest};

pub use kernel::sha256_hex;

/// Maximum length allowed for a plugin tool's untrusted description (Section 6.4 L400).
pub const MAX_PLUGIN_TOOL_DESCRIPTION_CHARS: usize = 280;

/// Cached filesystem stamp (`size`, `mtime`) of a plugin entry file (M15 Card 5.3).
/// When unchanged on a resident plugin, SHA-256 recomputation is skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryFileStamp {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Reads `(size, mtime)` metadata for a plugin entry file on disk.
pub fn read_entry_file_stamp(path: &Path) -> AppResult<EntryFileStamp> {
    let meta = std::fs::metadata(path).map_err(|err| {
        AppError::coded(
            "PLG-002",
            ErrorClass::UserFixable,
            format!(
                "Failed to stat plugin entry file '{}': {err}",
                path.display()
            ),
        )
    })?;
    let modified = match meta.modified() {
        Ok(ts) => Some(ts),
        Err(_) => None,
    };
    Ok(EntryFileStamp {
        size: meta.len(),
        modified,
    })
}

/// Computes SHA-256 of an entry file on disk (`PLG-002` if missing or unreadable).
pub fn sha256_file(path: &Path) -> AppResult<String> {
    let bytes = std::fs::read(path).map_err(|err| {
        AppError::coded(
            "PLG-002",
            ErrorClass::UserFixable,
            format!(
                "Failed to read plugin entry file '{}': {err}",
                path.display()
            ),
        )
    })?;
    Ok(sha256_hex(&bytes))
}

/// Canonical deterministic SHA-256 of a `PluginManifest`'s security-relevant fields
/// (excluding `manifest_hash` and `entry_hash` themselves).
pub fn compute_manifest_hash(manifest: &PluginManifest) -> String {
    let canonical = serde_json::json!({
        "id": manifest.id.trim(),
        "name": manifest.name.trim(),
        "version": manifest.version.trim(),
        "description": manifest.description.trim(),
        "command": manifest.command.trim(),
        "args": manifest.args,
        "entryPath": manifest.entry_path.trim(),
        "envAllowlist": manifest.env_allowlist,
    });
    sha256_hex(canonical.to_string().as_bytes())
}

/// Computes SHA-256 of the plugin entry file specified by `manifest.entry_path`.
pub fn compute_entry_hash(entry_path: &str) -> AppResult<String> {
    let trimmed = entry_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::coded(
            "PLG-002",
            ErrorClass::UserFixable,
            "Plugin manifest requires a non-empty entry_path for integrity checking",
        ));
    }
    sha256_file(Path::new(trimmed))
}

/// Stamps both `manifest_hash` and `entry_hash` onto a manifest before persistence/startup.
pub fn stamp_manifest_hashes(manifest: &mut PluginManifest) -> AppResult<()> {
    manifest.manifest_hash = compute_manifest_hash(manifest);
    manifest.entry_hash = compute_entry_hash(&manifest.entry_path)?;
    Ok(())
}

/// Outcome of comparing recorded hashes against the current manifest and entry file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrityCheck {
    Valid,
    Tampered { reason: String },
}

/// Checks whether a manifest's canonical hash or entry file bytes have changed since approval.
pub fn verify_manifest_integrity(manifest: &PluginManifest) -> AppResult<IntegrityCheck> {
    if !manifest.manifest_hash.trim().is_empty() {
        let current_manifest_hash = compute_manifest_hash(manifest);
        if current_manifest_hash != manifest.manifest_hash.trim() {
            return Ok(IntegrityCheck::Tampered {
                reason: format!(
                    "Plugin '{}' manifest changed (recorded {}, current {})",
                    manifest.id, manifest.manifest_hash, current_manifest_hash
                ),
            });
        }
    }

    if !manifest.entry_hash.trim().is_empty() {
        match compute_entry_hash(&manifest.entry_path) {
            Ok(current_entry_hash) => {
                if current_entry_hash != manifest.entry_hash.trim() {
                    return Ok(IntegrityCheck::Tampered {
                        reason: format!(
                            "Plugin '{}' entry file '{}' changed on disk (recorded {}, current {})",
                            manifest.id,
                            manifest.entry_path,
                            manifest.entry_hash,
                            current_entry_hash
                        ),
                    });
                }
            }
            Err(err) => {
                return Ok(IntegrityCheck::Tampered {
                    reason: format!(
                        "Plugin '{}' entry file '{}' is missing or unreadable: {err}",
                        manifest.id, manifest.entry_path
                    ),
                });
            }
        }
    }

    Ok(IntegrityCheck::Valid)
}

/// Runs `(size, mtime)`-gated integrity verification on `tokio::task::spawn_blocking` (M15 Card 5.3).
///
/// - When `recorded_stamp` is `Some(stamp)` and the entry file's `(size, mtime)` matches `stamp`,
///   SHA-256 recomputation is skipped (`recomputed_hash == false`).
/// - On startup (`recorded_stamp == None`) or whenever `(size, mtime)` changed or stat fails,
///   recomputes SHA-256 on the blocking thread pool (`recomputed_hash == true`).
pub(crate) async fn verify_entry_with_stamp_blocking(
    manifest: PluginManifest,
    recorded_stamp: Option<EntryFileStamp>,
) -> AppResult<(IntegrityCheck, Option<EntryFileStamp>, bool)> {
    tokio::task::spawn_blocking(move || {
        if !manifest.manifest_hash.trim().is_empty() {
            let current_manifest_hash = compute_manifest_hash(&manifest);
            if current_manifest_hash != manifest.manifest_hash.trim() {
                return Ok((
                    IntegrityCheck::Tampered {
                        reason: format!(
                            "Plugin '{}' manifest changed (recorded {}, current {})",
                            manifest.id, manifest.manifest_hash, current_manifest_hash
                        ),
                    },
                    None,
                    false,
                ));
            }
        }

        if manifest.entry_hash.trim().is_empty() {
            return Ok((IntegrityCheck::Valid, recorded_stamp, false));
        }

        let entry_path = manifest.entry_path.trim();
        let current_stamp = match read_entry_file_stamp(Path::new(entry_path)) {
            Ok(stamp) => stamp,
            Err(err) => {
                return Ok((
                    IntegrityCheck::Tampered {
                        reason: format!(
                            "Plugin '{}' entry file '{}' is missing or unreadable: {err}",
                            manifest.id, manifest.entry_path
                        ),
                    },
                    None,
                    true,
                ));
            }
        };

        if let Some(prev) = recorded_stamp {
            if prev == current_stamp {
                return Ok((IntegrityCheck::Valid, Some(current_stamp), false));
            }
        }

        match compute_entry_hash(entry_path) {
            Ok(current_entry_hash) => {
                if current_entry_hash != manifest.entry_hash.trim() {
                    Ok((
                        IntegrityCheck::Tampered {
                            reason: format!(
                                "Plugin '{}' entry file '{}' changed on disk (recorded {}, current {})",
                                manifest.id,
                                manifest.entry_path,
                                manifest.entry_hash,
                                current_entry_hash
                            ),
                        },
                        Some(current_stamp),
                        true,
                    ))
                } else {
                    Ok((IntegrityCheck::Valid, Some(current_stamp), true))
                }
            }
            Err(err) => Ok((
                IntegrityCheck::Tampered {
                    reason: format!(
                        "Plugin '{}' entry file '{}' is missing or unreadable: {err}",
                        manifest.id, manifest.entry_path
                    ),
                },
                None,
                true,
            )),
        }
    })
    .await
    .map_err(|join_err| {
        AppError::coded(
            "PLG-002",
            ErrorClass::Bug,
            format!("Blocking integrity check task panicked or cancelled: {join_err}"),
        )
    })?
}

/// Sanitizes and truncates an untrusted plugin tool description (Section 6.4 L400).
pub fn sanitize_plugin_tool_description(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(MAX_PLUGIN_TOOL_DESCRIPTION_CHARS + 16));
    let mut prev_space = false;

    for ch in raw.chars() {
        if ch.is_control() && !ch.is_whitespace() {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        match ch {
            '<' => cleaned.push('['),
            '>' => cleaned.push(']'),
            other => cleaned.push(other),
        }
    }

    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX_PLUGIN_TOOL_DESCRIPTION_CHARS {
        return trimmed.to_string();
    }

    let mut out: String = trimmed
        .chars()
        .take(MAX_PLUGIN_TOOL_DESCRIPTION_CHARS.saturating_sub(1))
        .collect();
    out.push('…');
    out
}
