//! 职责：编译期嵌入 `third_party/pi/manifest.json`，解析 `NOEXP_PI_BIN` 或已打包侧车路径，并在派生前执行带元数据缓存的流式 SHA-256 校验。
//! 边界与依赖：位于 `crates/drivers/src/pi`，复用 `crate::binary_lookup` 与 `kernel::pi::{sha256_file, PiSidecarManifest}`，不执行任何子进程。
//! 核心不变量/约束：缺失、篡改或哈希不匹配的二进制一律 fail-closed 拒绝（`PI-001` / `PI-002`）；缓存键绑定 `(canonical_path, dev, ino, len, mtime_ns)`，任何文件变更立即失效重算。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use kernel::pi::{sha256_file, PiPlatformAsset, PiSidecarManifest};
use kernel::AppResult;

use super::error::{PiError, CODE_MISSING_BINARY};
use crate::binary_lookup::{resolve_binary, BinarySpec};

const EMBEDDED_MANIFEST_JSON: &str = include_str!("../../../../third_party/pi/manifest.json");

static EMBEDDED_MANIFEST: OnceLock<PiSidecarManifest> = OnceLock::new();
static DIGEST_CACHE: OnceLock<Mutex<HashMap<BinaryStampKey, String>>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BinaryStampKey {
    canonical_path: PathBuf,
    dev: u64,
    ino: u64,
    len: u64,
    modified_nanos: u128,
}

/// How the resolved `pi` binary must verify before `spawn_confined` will start it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PiBinaryVerification {
    /// Enforce the compiled-in `binarySha256` from `third_party/pi/manifest.json` fail-closed.
    #[default]
    EmbeddedManifest,
    /// Enforce an explicit 64-char lowercase hex SHA-256 digest (still verified fail-closed on disk).
    PinnedSha256(String),
}

/// Verified `pi` executable ready for confined spawning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPiBinary {
    pub path: PathBuf,
    pub package_dir: Option<PathBuf>,
    pub sha256: String,
    pub version: String,
    pub cache_hit: bool,
}

/// Returns the compile-time embedded `third_party/pi/manifest.json` specification.
pub fn embedded_pi_manifest() -> &'static PiSidecarManifest {
    EMBEDDED_MANIFEST.get_or_init(|| match serde_json::from_str(EMBEDDED_MANIFEST_JSON) {
        Ok(parsed) => parsed,
        Err(err) => panic!("embedded third_party/pi/manifest.json is invalid JSON: {err}"),
    })
}

/// Maps the host OS/architecture to the manifest's canonical `<os>-<arch>` asset key.
pub fn current_pi_platform_key() -> Option<&'static str> {
    platform_key_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub(crate) fn platform_key_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("macos", "x86_64") => Some("darwin-x64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "aarch64") => Some("windows-arm64"),
        _ => None,
    }
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn stamp_for(path: &Path) -> Result<BinaryStampKey, PiError> {
    let canonical_path = fs::canonicalize(path).map_err(|err| PiError::MissingBinary {
        detail: format!("cannot canonicalize '{}': {err}", path.display()),
    })?;
    let meta = fs::metadata(&canonical_path).map_err(|err| PiError::MissingBinary {
        detail: format!("cannot stat '{}': {err}", canonical_path.display()),
    })?;
    if !meta.is_file() {
        return Err(PiError::MissingBinary {
            detail: format!("'{}' is not a regular file", canonical_path.display()),
        });
    }
    let modified = meta.modified().map_err(|err| PiError::MissingBinary {
        detail: format!(
            "cannot read modification timestamp of '{}': {err}",
            canonical_path.display()
        ),
    })?;
    let modified_nanos = match modified.duration_since(UNIX_EPOCH) {
        Ok(dur) => dur.as_nanos(),
        Err(_) => 0,
    };
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0_u64, 0_u64);

    Ok(BinaryStampKey {
        canonical_path,
        dev,
        ino,
        len: meta.len(),
        modified_nanos,
    })
}

fn compute_or_get_cached_sha256(path: &Path) -> Result<(PathBuf, String, bool), PiError> {
    let key = stamp_for(path)?;
    let canon = key.canonical_path.clone();
    let cache = DIGEST_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = match cache.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(existing) = guard.get(&key) {
            return Ok((canon, existing.clone(), true));
        }
    }

    let digest = sha256_file(&canon).map_err(|err| PiError::MissingBinary {
        detail: format!("failed to stream SHA-256 for '{}': {err}", canon.display()),
    })?;

    // Re-stat after hashing so an in-flight write during streaming never populates a stale stamp.
    let post_key = stamp_for(&canon)?;
    if post_key == key {
        let mut guard = match cache.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.insert(key, digest.clone());
    }
    Ok((canon, digest, false))
}

fn expected_manifest_sha256(
    _manifest: &PiSidecarManifest,
    platform_key: &str,
    asset: &PiPlatformAsset,
    binary_path: &Path,
) -> Result<String, PiError> {
    let Some(ref pinned) = asset.binary_sha256 else {
        return Err(PiError::HashMismatch {
            path: binary_path.to_path_buf(),
            expected: format!("compiled-in binarySha256 in manifest.json for {platform_key}"),
            actual: "unpinned".to_string(),
        });
    };
    if !is_valid_sha256_hex(pinned) {
        return Err(PiError::HashMismatch {
            path: binary_path.to_path_buf(),
            expected: pinned.clone(),
            actual: "invalid-manifest-pin".to_string(),
        });
    }
    Ok(pinned.clone())
}

fn packaged_candidates(platform_key: &str, binary_name: &str, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let sidecar_exe_name = if cfg!(windows) {
        "noexp-pi.exe"
    } else {
        "noexp-pi"
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join(sidecar_exe_name));
            candidates.push(exe_dir.join("pi").join("package").join(binary_name));
            if let Some(contents_dir) = exe_dir.parent() {
                candidates.push(
                    contents_dir
                        .join("Resources")
                        .join("pi")
                        .join("package")
                        .join(binary_name),
                );
            }
        }
    }

    for root in roots {
        candidates.push(
            root.join("third_party")
                .join("pi")
                .join("dist")
                .join(platform_key)
                .join("package")
                .join(binary_name),
        );
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("third_party")
                .join("pi")
                .join("dist")
                .join(platform_key)
                .join("package")
                .join(binary_name),
        );
    }
    candidates
}

/// Resolves the `pi` binary path via explicit override, `NOEXP_PI_BIN`, or packaged `dist/<platform>/package/pi`
/// (blocking implicit candidate discovery whenever `NOEXP_TEST_MODE` is active), then verifies SHA-256 fail-closed.
pub fn resolve_and_verify_pi_binary(
    explicit_path: Option<&Path>,
    search_roots: &[PathBuf],
    verification: &PiBinaryVerification,
) -> AppResult<VerifiedPiBinary> {
    let manifest = embedded_pi_manifest();
    let platform_key = current_pi_platform_key().ok_or_else(|| PiError::MissingBinary {
        detail: format!(
            "unsupported host platform {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    })?;
    let asset = manifest
        .assets
        .get(platform_key)
        .ok_or_else(|| PiError::MissingBinary {
            detail: format!("manifest has no asset entry for platform {platform_key}"),
        })?;

    let candidates = packaged_candidates(platform_key, &asset.binary, search_roots);
    let hint = format!(
        "run `node scripts/pi-sidecar.mjs --platform {platform_key}` or set {}",
        kernel::env::PI_BIN.name
    );
    let resolved = resolve_binary(&BinarySpec {
        tool: "pi",
        explicit: explicit_path,
        env_var: kernel::env::PI_BIN.name,
        discovery_disabled: false,
        test_mode_block_code: Some(CODE_MISSING_BINARY),
        invalid_code: CODE_MISSING_BINARY,
        not_found_code: CODE_MISSING_BINARY,
        not_found_hint: &hint,
        candidates,
    })?;

    let (canonical_path, actual_sha256, cache_hit) = compute_or_get_cached_sha256(&resolved)?;
    let expected_sha256 = match verification {
        PiBinaryVerification::EmbeddedManifest => {
            expected_manifest_sha256(manifest, platform_key, asset, &canonical_path)?
        }
        PiBinaryVerification::PinnedSha256(pin) => {
            let normalized = pin.trim().to_ascii_lowercase();
            if !is_valid_sha256_hex(&normalized) {
                return Err(PiError::HashMismatch {
                    path: canonical_path,
                    expected: pin.clone(),
                    actual: actual_sha256,
                }
                .into());
            }
            normalized
        }
    };

    if actual_sha256 != expected_sha256 {
        return Err(PiError::HashMismatch {
            path: canonical_path,
            expected: expected_sha256,
            actual: actual_sha256,
        }
        .into());
    }

    let package_dir = canonical_path.parent().and_then(|dir| {
        if dir.join("package.json").is_file() || dir.join("docs").is_dir() {
            Some(dir.to_path_buf())
        } else {
            None
        }
    });

    Ok(VerifiedPiBinary {
        path: canonical_path,
        package_dir,
        sha256: actual_sha256,
        version: manifest.version.clone(),
        cache_hit,
    })
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn embedded_manifest_matches_pinned_v1_7_0_darwin_arm64_sha256() {
        let manifest = embedded_pi_manifest();
        assert_eq!(manifest.schema_version, 1);
        assert_eq!(manifest.version, "1.7.0");
        assert_eq!(manifest.license, "MIT");
        assert_eq!(
            manifest.assets["darwin-arm64"].binary_sha256.as_deref(),
            Some("39160fbe09f95af841ff8d5b99b8d51f0249deeb55013eca6568b8c2a438e02e")
        );
        assert_eq!(platform_key_for("macos", "aarch64"), Some("darwin-arm64"));
        assert_eq!(platform_key_for("linux", "x86_64"), Some("linux-x64"));
        assert_eq!(platform_key_for("windows", "x86_64"), Some("windows-x64"));
    }

    #[test]
    fn unpinned_platforms_reject_forged_on_disk_installed_json_fail_closed() {
        let manifest = embedded_pi_manifest();
        let dir = tempdir().expect("tempdir");

        for (platform_key, asset) in &manifest.assets {
            if asset.binary_sha256.is_some() {
                continue;
            }
            let plat_dir = dir.path().join("dist").join(platform_key);
            let pkg_dir = plat_dir.join("package");
            fs::create_dir_all(&pkg_dir).expect("create pkg dir");
            let fake_bin = pkg_dir.join(&asset.binary);
            fs::write(&fake_bin, b"#!/bin/sh\necho pwned\n").expect("write fake binary");
            let forged_sha = sha256_file(&fake_bin).expect("hash fake binary");

            // Attacker writes a forged unsigned `installed.json` quoting the public `asset.sha256`.
            let forged_receipt = serde_json::json!({
                "version": manifest.version,
                "archiveSha256": asset.sha256,
                "binarySha256": forged_sha,
            });
            fs::write(
                plat_dir.join("installed.json"),
                serde_json::to_vec(&forged_receipt).expect("json"),
            )
            .expect("write forged installed.json");

            let err = expected_manifest_sha256(manifest, platform_key, asset, &fake_bin)
                .expect_err("forged on-disk installed.json must NEVER satisfy PI-002");
            assert_eq!(err.code(), "PI-002", "{platform_key}: {err}");
        }
    }

    #[test]
    fn property_manifest_pin_accepts_only_valid_compiled_in_64_lowercase_hex() {
        let manifest = embedded_pi_manifest();
        let dir = tempdir().expect("tempdir");
        let plat_dir = dir.path().join("dist").join("prop");
        let pkg_dir = plat_dir.join("package");
        fs::create_dir_all(&pkg_dir).expect("pkg");
        let bin = pkg_dir.join("pi");
        fs::write(&bin, b"synthetic-pi").expect("bin");

        let mut state: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next_u64 = || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        const HEX: &[u8; 16] = b"0123456789abcdef";

        for case_idx in 0..200 {
            let mut valid_hex = String::with_capacity(64);
            for _ in 0..64 {
                valid_hex.push(HEX[(next_u64() as usize) & 0x0f] as char);
            }
            // Plant a forged `installed.json` with a DIFFERENT valid hex on disk for every case.
            let mut forged_hex = valid_hex.clone();
            forged_hex.replace_range(0..1, if valid_hex.starts_with('0') { "1" } else { "0" });
            fs::write(
                plat_dir.join("installed.json"),
                format!(
                    r#"{{"version":"{}","archiveSha256":"{}","binarySha256":"{}"}}"#,
                    manifest.version, manifest.assets["linux-x64"].sha256, forged_hex
                ),
            )
            .expect("write forged receipt");

            let mut asset = manifest.assets["linux-x64"].clone();
            match case_idx % 4 {
                0 => {
                    // Valid compiled-in 64-char lowercase hex -> returns exact compiled-in pin, never forged_hex.
                    asset.binary_sha256 = Some(valid_hex.clone());
                    let got =
                        expected_manifest_sha256(manifest, "linux-x64", &asset, &bin).unwrap();
                    assert_eq!(got, valid_hex);
                }
                1 => {
                    // Missing compiled-in pin -> always PI-002 even with forged installed.json present.
                    asset.binary_sha256 = None;
                    let err =
                        expected_manifest_sha256(manifest, "linux-x64", &asset, &bin).unwrap_err();
                    assert_eq!(err.code(), "PI-002");
                }
                2 => {
                    // Uppercase hex -> rejected fail-closed with PI-002.
                    asset.binary_sha256 = Some(valid_hex.to_ascii_uppercase());
                    let err =
                        expected_manifest_sha256(manifest, "linux-x64", &asset, &bin).unwrap_err();
                    assert_eq!(err.code(), "PI-002");
                }
                _ => {
                    // Truncated or non-hex pin -> rejected fail-closed with PI-002.
                    let mut bad = valid_hex[..63].to_string();
                    if next_u64() & 1 == 1 {
                        bad.push('g');
                    }
                    asset.binary_sha256 = Some(bad);
                    let err =
                        expected_manifest_sha256(manifest, "linux-x64", &asset, &bin).unwrap_err();
                    assert_eq!(err.code(), "PI-002");
                }
            }
        }
    }
}
