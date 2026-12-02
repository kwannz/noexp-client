//! Real-time workspace LOC, shared-module reuse, and completeness scanner
//! (`crates/app/src/code_metrics.rs`).
//!
//! Strictly obeys Rule 2 (zero `std::process::Command`, pure `std::fs` traversal) and
//! Rule 10 (compact, well under 1,000 lines). Computes real metrics from disk and `Store`
//! with zero fabricated numbers.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kernel::{
    AppError, AppResult, ErrorClass, WorkTaskStatus,
};
use store::SqliteStore;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)] #[serde(rename_all = "camelCase")]
pub struct ReuseMetric { pub module_path: String, pub import_count: u32, pub lines: u32 }
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)] #[serde(rename_all = "camelCase")]
pub struct CodeMetricsSnapshot {
    pub total_files: u32, pub total_loc: u32, pub rust_loc: u32, pub ts_loc: u32, pub test_loc: u32,
    pub kernel_loc: u32, pub max_file_loc: u32, pub max_file_path: String, pub completeness_pct: u8,
    pub top_reused: Vec<ReuseMetric>, pub generated_at: String,
}

const SKIP_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "dist",
    ".git",
    ".worktrees",
    "src-tauri",
    ".vscode",
    ".idea",
];

const MAX_REUSE_ENTRIES: usize = 15;
const RULE10_MAX_FILE_LINES: u32 = 1_000;

/// Per-crate or per-frontend-directory LOC summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaLocSummary {
    pub area: String,
    pub files: u32,
    pub prod_loc: u32,
    pub test_loc: u32,
    pub max_file_loc: u32,
    pub max_file_path: String,
}

/// Detailed progress completeness breakdown across ledger, tasks, todos, and Rule 17.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletenessBreakdown {
    pub ledger_closed: u32,
    pub ledger_total: u32,
    pub tasks_done: u32,
    pub tasks_total: u32,
    pub todos_done: u32,
    pub todos_total: u32,
    pub rule17_score_pct: u8,
    pub overall_pct: u8,
}

/// Full detailed scan output combining the kernel `CodeMetricsSnapshot` DTO with area &
/// completeness breakdowns for diagnostics and CLI reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailedWorkspaceMetrics {
    pub snapshot: CodeMetricsSnapshot,
    pub by_area: Vec<AreaLocSummary>,
    pub completeness: CompletenessBreakdown,
}

/// Resolves the workspace root directory containing `Cargo.toml`, `crates/`, and `src/`.
pub fn resolve_workspace_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        if let Some(found) = ascend_to_workspace_root(&cwd) {
            return found;
        }
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(found) = ascend_to_workspace_root(&manifest_dir) {
        return found;
    }
    PathBuf::from(".")
}

fn ascend_to_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut cursor = Some(start);
    for _ in 0..8 {
        let dir = cursor?;
        if dir.join("Cargo.toml").is_file()
            && dir.join("crates").is_dir()
            && dir.join("src").is_dir()
        {
            return Some(dir.to_path_buf());
        }
        cursor = dir.parent();
    }
    None
}

/// Pure `std::time` UTC RFC-3339 formatter (zero extra crate dependencies).
fn utc_now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (exact Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn should_skip_dir(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || name.starts_with(".test-cache")
}

fn collect_files_recursive(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) -> AppResult<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|err| {
        AppError::coded(
            "APP-051",
            ErrorClass::UserFixable,
            format!("Failed to read directory '{}': {err}", dir.display()),
        )
    })?;
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if !should_skip_dir(name) {
                collect_files_recursive(&path, exts, out)?;
            }
        } else if ft.is_file() {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if exts.contains(&ext) {
                    out.push(path);
                }
            }
        }
    }
    Ok(())
}

fn rel_slash(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    kernel::normalize_path_separators(&rel.to_string_lossy())
}

/// Splits Rust source lines into `(prod_lines, test_lines)` using `#[cfg(test)]` tail detection.
fn split_rust_prod_and_test_lines(rel_path: &str, content: &str) -> (u32, u32) {
    let total = content.lines().count() as u32;
    let is_dedicated_test_file = rel_path.contains("/tests/")
        || rel_path.ends_with("/tests.rs")
        || rel_path.ends_with("_tests.rs")
        || rel_path.contains("/tests_");
    if is_dedicated_test_file {
        return (0, total);
    }

    let lines: Vec<&str> = content.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == "#[cfg(test)]" {
            let next = lines.get(idx + 1).map(|l| l.trim()).unwrap_or("");
            if next.starts_with("mod ") || next.starts_with("pub mod ") {
                let prod = idx as u32;
                return (prod, total.saturating_sub(prod));
            }
        }
    }
    (total, 0)
}

fn classify_area(rel_path: &str) -> String {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() >= 2 && parts[0] == "crates" {
        return format!("crates/{}", parts[1]);
    }
    if parts.len() >= 3 && parts[0] == "src" && parts[1] == "features" {
        return format!("src/features/{}", parts[2]);
    }
    if parts.len() >= 2 && parts[0] == "src" {
        return format!("src/{}", parts[1]);
    }
    if parts.first() == Some(&"tests") {
        return "tests".to_string();
    }
    "other".to_string()
}

struct SharedTarget {
    module_path: &'static str,
    rel_dir_or_file: &'static str,
    patterns: &'static [&'static str],
    lang: &'static str,
}

const SHARED_REUSE_TARGETS: &[SharedTarget] = &[
    SharedTarget {
        module_path: "crates/kernel",
        rel_dir_or_file: "crates/kernel/src",
        patterns: &["use kernel::", "kernel::"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/store",
        rel_dir_or_file: "crates/store/src",
        patterns: &["use store::", "store::"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/net",
        rel_dir_or_file: "crates/net/src",
        patterns: &["use net::", "net::"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/drivers",
        rel_dir_or_file: "crates/drivers/src",
        patterns: &["use drivers::", "drivers::"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/core/src/guard",
        rel_dir_or_file: "crates/core/src/guard",
        patterns: &["crate::guard", "core::guard"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/core/src/tools",
        rel_dir_or_file: "crates/core/src/tools",
        patterns: &["crate::tools", "core::tools"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/core/src/prompt",
        rel_dir_or_file: "crates/core/src/prompt",
        patterns: &["crate::prompt", "core::prompt"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "crates/core/src/orchestrate",
        rel_dir_or_file: "crates/core/src/orchestrate",
        patterns: &["crate::orchestrate", "core::orchestrate"],
        lang: "rs",
    },
    SharedTarget {
        module_path: "@/core/i18n",
        rel_dir_or_file: "src/core/i18n",
        patterns: &["@/core/i18n"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/core/transport",
        rel_dir_or_file: "src/core/transport",
        patterns: &["@/core/transport"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/core/bindings",
        rel_dir_or_file: "src/core/bindings",
        patterns: &["@/core/bindings"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/core/errors",
        rel_dir_or_file: "src/core/errors",
        patterns: &["@/core/errors"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/ui/primitives",
        rel_dir_or_file: "src/ui/primitives.tsx",
        patterns: &["@/ui/primitives"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/ui/utils",
        rel_dir_or_file: "src/ui/utils.ts",
        patterns: &["@/ui/utils"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/ui/ime",
        rel_dir_or_file: "src/ui/ime.ts",
        patterns: &["@/ui/ime"],
        lang: "ts",
    },
    SharedTarget {
        module_path: "@/ui/phase",
        rel_dir_or_file: "src/ui/phase.ts",
        patterns: &["@/ui/phase"],
        lang: "ts",
    },
];

fn parse_fix_ledger_progress(root: &Path) -> (u32, u32) {
    let ledger_path = root.join("docs").join("fix-ledger.md");
    let Ok(raw) = fs::read_to_string(&ledger_path) else {
        return (0, 0);
    };
    let mut total = 0u32;
    let mut closed = 0u32;
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("| ") {
            continue;
        }
        let mut cols = trimmed.split('|').map(str::trim);
        let _leading = cols.next();
        let Some(id_col) = cols.next() else {
            continue;
        };
        let Some(desc_col) = cols.next() else {
            continue;
        };
        if is_ledger_id(id_col) {
            total += 1;
            if desc_col.contains("已修") {
                closed += 1;
            }
        }
    }
    (closed, total)
}

fn is_ledger_id(token: &str) -> bool {
    let Some((prefix, num)) = token.split_once('-') else {
        return false;
    };
    prefix.len() == 1
        && prefix.bytes().all(|b| b.is_ascii_uppercase())
        && num.len() == 2
        && num.bytes().all(|b| b.is_ascii_digit())
}

fn compute_rule17_score(root: &Path, max_file_loc: u32, test_loc: u32) -> u8 {
    let checks = [
        root.join("crates/app/src/dispatch.rs").is_file(),
        root.join("src/App.tsx").is_file() && root.join("src/features").is_dir(),
        root.join("src/core/i18n/en.ts").is_file()
            && root.join("src/core/i18n/zh-CN.ts").is_file()
            && root.join("src/core/i18n/zh-TW.ts").is_file(),
        test_loc > 0 && root.join("tests").is_dir(),
        root.join("README.md").is_file() && root.join("docs/glossary.md").is_file(),
        max_file_loc > 0 && max_file_loc <= RULE10_MAX_FILE_LINES,
    ];
    let passed = checks.iter().filter(|&&ok| ok).count() as u32;
    ((passed * 100) / (checks.len() as u32)) as u8
}

/// Scans the workspace purely via `std::fs` (zero subprocesses) and returns the full
/// `DetailedWorkspaceMetrics` breakdown alongside the frozen kernel `CodeMetricsSnapshot`.
pub fn collect_detailed_workspace_metrics(
    root: &Path,
    store: Option<&SqliteStore>,
) -> AppResult<DetailedWorkspaceMetrics> {
    let mut rust_files = Vec::new();
    let mut ts_files = Vec::new();
    let mut test_js_files = Vec::new();

    collect_files_recursive(&root.join("crates"), &["rs"], &mut rust_files)?;
    collect_files_recursive(&root.join("src"), &["ts", "tsx"], &mut ts_files)?;
    collect_files_recursive(&root.join("tests"), &["mjs", "ts"], &mut test_js_files)?;

    rust_files.sort();
    ts_files.sort();
    test_js_files.sort();

    let mut total_files: u32 = 0;
    let mut rust_prod_loc: u32 = 0;
    let mut ts_prod_loc: u32 = 0;
    let mut test_loc: u32 = 0;
    let mut kernel_loc: u32 = 0;
    let mut max_file_loc: u32 = 0;
    let mut max_file_path = String::new();

    let mut area_map: HashMap<String, AreaLocSummary> = HashMap::new();
    let mut reuse_counts: HashMap<&'static str, u32> = HashMap::new();
    let mut target_lines: HashMap<&'static str, u32> = HashMap::new();

    let mut record_area = |area: String, prod: u32, test: u32, file_total: u32, rel_path: &str| {
        let entry = area_map.entry(area.clone()).or_insert_with(|| AreaLocSummary {
            area,
            files: 0,
            prod_loc: 0,
            test_loc: 0,
            max_file_loc: 0,
            max_file_path: String::new(),
        });
        entry.files += 1;
        entry.prod_loc += prod;
        entry.test_loc += test;
        if file_total > entry.max_file_loc {
            entry.max_file_loc = file_total;
            entry.max_file_path = rel_path.to_string();
        }
    };

    for path in &rust_files {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        let rel_path = rel_slash(root, path);
        let file_lines = content.lines().count() as u32;
        let (prod, tests) = split_rust_prod_and_test_lines(&rel_path, &content);

        total_files += 1;
        rust_prod_loc += prod;
        test_loc += tests;

        // Kernel files are capped per file at 1,500 lines by `pnpm check` rule 15
        // (ADR-012), not by Rule 10, so they are not candidates for the Rule 10 maximum.
        if rel_path.starts_with("crates/kernel/src/") && rel_path.ends_with(".rs") {
            kernel_loc += file_lines;
        } else if file_lines > max_file_loc {
            max_file_loc = file_lines;
            max_file_path = rel_path.clone();
        }
        record_area(classify_area(&rel_path), prod, tests, file_lines, &rel_path);

        for target in SHARED_REUSE_TARGETS.iter().filter(|t| t.lang == "rs") {
            if rel_path.starts_with(target.rel_dir_or_file) {
                *target_lines.entry(target.module_path).or_insert(0) += file_lines;
            } else if target.patterns.iter().any(|pat| content.contains(pat)) {
                *reuse_counts.entry(target.module_path).or_insert(0) += 1;
            }
        }
    }

    for path in &ts_files {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        let rel_path = rel_slash(root, path);
        let file_lines = content.lines().count() as u32;

        total_files += 1;
        ts_prod_loc += file_lines;
        if file_lines > max_file_loc {
            max_file_loc = file_lines;
            max_file_path = rel_path.clone();
        }
        record_area(classify_area(&rel_path), file_lines, 0, file_lines, &rel_path);

        for target in SHARED_REUSE_TARGETS.iter().filter(|t| t.lang == "ts") {
            if rel_path == target.rel_dir_or_file || rel_path.starts_with(target.rel_dir_or_file) {
                *target_lines.entry(target.module_path).or_insert(0) += file_lines;
            } else if target.patterns.iter().any(|pat| content.contains(pat)) {
                *reuse_counts.entry(target.module_path).or_insert(0) += 1;
            }
        }
    }

    for path in &test_js_files {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        let rel_path = rel_slash(root, path);
        let file_lines = content.lines().count() as u32;
        total_files += 1;
        test_loc += file_lines;
        record_area("tests".to_string(), 0, file_lines, file_lines, &rel_path);
    }

    let mut top_reused: Vec<ReuseMetric> = SHARED_REUSE_TARGETS
        .iter()
        .filter_map(|target| {
            let import_count = reuse_counts.get(target.module_path).copied().unwrap_or(0);
            let lines = target_lines.get(target.module_path).copied().unwrap_or(0);
            if import_count == 0 && lines == 0 {
                return None;
            }
            Some(ReuseMetric {
                module_path: target.module_path.to_string(),
                import_count,
                lines,
            })
        })
        .collect();
    top_reused.sort_by(|a, b| {
        b.import_count
            .cmp(&a.import_count)
            .then(a.module_path.cmp(&b.module_path))
    });
    top_reused.truncate(MAX_REUSE_ENTRIES);

    let (ledger_closed, ledger_total) = parse_fix_ledger_progress(root);
    let (tasks_done, tasks_total, tasks_avg_pct) = match store.and_then(|s| s.list_work_tasks(None, None, None).ok()) {
        Some(tasks) if !tasks.is_empty() => {
            let total = tasks.len() as u32;
            let done = tasks
                .iter()
                .filter(|t| t.status == WorkTaskStatus::Done)
                .count() as u32;
            let sum_pct: u32 = tasks.iter().map(|t| u32::from(t.progress_pct.min(100))).sum();
            (done, total, Some((sum_pct / total) as u8))
        }
        _ => (0, 0, None),
    };
    let (todos_done, todos_total, todos_pct) = match store.and_then(|s| s.list_todos(true, None).ok()) {
        Some(todos) if !todos.is_empty() => {
            let total = todos.len() as u32;
            let done = todos.iter().filter(|t| t.done).count() as u32;
            (done, total, Some(((done * 100) / total) as u8))
        }
        _ => (0, 0, None),
    };

    let rule17_score_pct = compute_rule17_score(root, max_file_loc, test_loc);
    let mut score_components: Vec<u32> = vec![u32::from(rule17_score_pct)];
    if let Some(pct) = (ledger_closed * 100).checked_div(ledger_total) {
        score_components.push(pct);
    }
    if let Some(tp) = tasks_avg_pct {
        score_components.push(u32::from(tp));
    }
    if let Some(tdp) = todos_pct {
        score_components.push(u32::from(tdp));
    }
    let overall_pct = (score_components.iter().sum::<u32>() / score_components.len() as u32)
        .min(100) as u8;

    let mut by_area: Vec<AreaLocSummary> = area_map.into_values().collect();
    by_area.sort_by(|a, b| a.area.cmp(&b.area));

    let total_loc = rust_prod_loc + ts_prod_loc + test_loc;
    let snapshot = CodeMetricsSnapshot {
        total_files,
        total_loc,
        rust_loc: rust_prod_loc,
        ts_loc: ts_prod_loc,
        test_loc,
        kernel_loc,
        max_file_loc,
        max_file_path,
        completeness_pct: overall_pct,
        top_reused,
        generated_at: utc_now_rfc3339(),
    };

    Ok(DetailedWorkspaceMetrics {
        snapshot,
        by_area,
        completeness: CompletenessBreakdown {
            ledger_closed,
            ledger_total,
            tasks_done,
            tasks_total,
            todos_done,
            todos_total,
            rule17_score_pct,
            overall_pct,
        },
    })
}

/// Canonical entry point for `AppContext::get_code_metrics` (wired in Phase 3B).
pub fn collect_workspace_metrics(root: &Path, store: &SqliteStore) -> AppResult<CodeMetricsSnapshot> {
    Ok(collect_detailed_workspace_metrics(root, Some(store))?.snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_rust_prod_and_cfg_test_sections() {
        let src = "pub fn a() {}\npub fn b() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
        let (prod, test) = split_rust_prod_and_test_lines("crates/app/src/foo.rs", src);
        assert_eq!(prod, 2);
        assert_eq!(test, 5);
        assert_eq!(
            split_rust_prod_and_test_lines("crates/server/tests/e2e.rs", src),
            (0, 7)
        );
    }

    #[test]
    fn parses_ledger_closed_and_total_counts() {
        let md = "# Ledger\n| ID | Status |\n|---|---|\n| S-01 | 已修 |\n| S-02 | 待修 |\n| R-01 | 已修复 |\n";
        let dir = std::env::temp_dir().join(format!(
            "noexp_metrics_ledger_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let docs = dir.join("docs");
        fs::create_dir_all(&docs).expect("create temp docs");
        fs::write(docs.join("fix-ledger.md"), md).expect("write temp ledger");
        assert_eq!(parse_fix_ledger_progress(&dir), (2, 3));
        let removed = fs::remove_dir_all(&dir);
        assert!(removed.is_ok());
    }

    #[test]
    fn kernel_files_are_left_out_of_the_rule10_largest_file() {
        // KERNEL-CAP-02: kernel files are capped per file at 1,500 lines by check rule 15,
        // so a 1,200-line kernel file is neither the Rule 10 maximum nor a Rule 10 failure.
        let dir = tempfile::tempdir().expect("temp workspace");
        let kernel_src = dir.path().join("crates/kernel/src");
        let core_src = dir.path().join("crates/core/src");
        fs::create_dir_all(&kernel_src).expect("kernel src");
        fs::create_dir_all(&core_src).expect("core src");
        fs::write(kernel_src.join("types.rs"), "pub const A: u8 = 1;\n".repeat(1_200)).expect("kernel file");
        fs::write(core_src.join("lib.rs"), "pub const B: u8 = 2;\n".repeat(40)).expect("core file");
        let snap = collect_detailed_workspace_metrics(dir.path(), None).expect("scan").snapshot;
        assert_eq!(snap.kernel_loc, 1_200);
        assert_eq!((snap.max_file_loc, snap.max_file_path.as_str()), (40, "crates/core/src/lib.rs"));
    }

    #[test]
    fn resolves_workspace_root_with_cargo_toml() {
        let root = resolve_workspace_root();
        assert!(root.join("Cargo.toml").is_file(), "expected Cargo.toml at {}", root.display());
    }
}
