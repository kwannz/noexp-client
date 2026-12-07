//! 职责：安全发现 `~/.agents/skills/*/SKILL.md` 与已绑定工作区 `.agents/skills/*/SKILL.md` 可移植技能并解析前置元数据。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `super::config::is_allowed_mcp_host_file_path` 路径安全守卫与 `kernel::PiDiscoveredSkill`。
//! 核心不变量/约束：强制 canonicalize 后校验父目录严格位于 `.agents/skills` 根目录之下，阻断符号链接越界读取敏感目录或 `data_dir`。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use kernel::PiDiscoveredSkill;

use super::config::is_allowed_mcp_host_file_path;

#[derive(Debug, Clone, Default)]
pub(crate) struct DiscoveredPortableSkills {
    pub(crate) skill_files: Vec<PathBuf>,
    pub(crate) skill_roots: Vec<PathBuf>,
    pub(crate) items: Vec<PiDiscoveredSkill>,
}

fn strip_yaml_quotes(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].trim().to_string()
    } else {
        t.to_string()
    }
}

fn parse_skill_frontmatter(raw: &str, fallback_name: &str) -> (String, String) {
    let mut name = fallback_name.to_string();
    let mut description = String::new();
    let mut lines = raw.lines();
    if lines.next().map(str::trim) == Some("---") {
        for line in lines {
            let trimmed = line.trim();
            if trimmed == "---" {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("name:") {
                let parsed = strip_yaml_quotes(rest);
                if !parsed.is_empty() {
                    name = parsed;
                }
            } else if let Some(rest) = trimmed.strip_prefix("description:") {
                let parsed = strip_yaml_quotes(rest);
                if !parsed.is_empty() {
                    description = parsed;
                }
            }
        }
    }
    if description.is_empty() {
        description = format!("Agent skill '{name}'");
    }
    (name, description)
}

fn is_symlink_path(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
fn scan_skills_root(
    anchor_root: &Path,
    base_dir: &Path,
    scope: &str,
    data_dir: &Path,
    home: Option<&Path>,
    seen_files: &mut BTreeSet<PathBuf>,
    seen_roots: &mut BTreeSet<PathBuf>,
    seen_names: &mut BTreeSet<String>,
    out: &mut DiscoveredPortableSkills,
) {
    // Reject symlinked `.agents` or `.agents/skills` root directories fail-closed.
    if is_symlink_path(base_dir) || base_dir.parent().is_some_and(is_symlink_path) {
        return;
    }
    let Ok(canon_anchor) = fs::canonicalize(anchor_root) else {
        return;
    };
    let Ok(canon_base) = fs::canonicalize(base_dir) else {
        return;
    };
    if !canon_base.is_dir() || !canon_base.starts_with(&canon_anchor) {
        return;
    }
    let Ok(entries) = fs::read_dir(&canon_base) else {
        return;
    };
    let mut child_dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    child_dirs.sort();

    for child in child_dirs {
        let candidate_md = child.join("SKILL.md");
        if !candidate_md.is_file() {
            continue;
        }
        let Ok(canon_md) = fs::canonicalize(&candidate_md) else {
            continue;
        };
        if !canon_md.is_file() {
            continue;
        }
        let Some(canon_parent) = canon_md.parent() else {
            continue;
        };
        // Fail-closed symlink escape check: canonical skill folder must remain inside canonical `.agents/skills`.
        if !canon_parent.starts_with(&canon_base) {
            continue;
        }
        if !is_allowed_mcp_host_file_path(&canon_md, data_dir, home) {
            continue;
        }
        if !seen_files.insert(canon_md.clone()) {
            continue;
        }
        let fallback_name = canon_parent
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("skill");
        let raw = match fs::read_to_string(&canon_md) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!(module = "PI", path = %canon_md.display(), error = %err, "Failed reading portable SKILL.md");
                String::new()
            }
        };
        let (name, description) = parse_skill_frontmatter(&raw, fallback_name);
        if !seen_names.insert(name.to_ascii_lowercase()) {
            continue;
        }
        if seen_roots.insert(canon_parent.to_path_buf()) {
            out.skill_roots.push(canon_parent.to_path_buf());
        }
        out.skill_files.push(canon_md.clone());
        out.items.push(PiDiscoveredSkill {
            name,
            description,
            path: canon_md.to_string_lossy().into_owned(),
            scope: scope.to_string(),
        });
    }
}

pub(crate) fn discover_portable_skills_with_home(
    data_dir: &Path,
    home: Option<&Path>,
    bound_workspace: Option<&Path>,
) -> DiscoveredPortableSkills {
    let mut out = DiscoveredPortableSkills::default();
    let mut seen_files = BTreeSet::new();
    let mut seen_roots = BTreeSet::new();
    let mut seen_names = BTreeSet::new();
    if let Some(ws) = bound_workspace {
        scan_skills_root(
            ws,
            &ws.join(".agents").join("skills"),
            "workspace",
            data_dir,
            home,
            &mut seen_files,
            &mut seen_roots,
            &mut seen_names,
            &mut out,
        );
    }
    if let Some(home_dir) = home {
        scan_skills_root(
            home_dir,
            &home_dir.join(".agents").join("skills"),
            "user",
            data_dir,
            Some(home_dir),
            &mut seen_files,
            &mut seen_roots,
            &mut seen_names,
            &mut out,
        );
    }
    out
}

pub(crate) fn discover_portable_skills(
    data_dir: &Path,
    bound_workspace: Option<&Path>,
) -> DiscoveredPortableSkills {
    let home = kernel::home_dir();
    discover_portable_skills_with_home(data_dir, home.as_deref(), bound_workspace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::test_runner::{Config, TestRunner};

    #[test]
    fn portable_skills_reject_symlink_escapes_and_admit_valid_skills() {
        let mut runner = TestRunner::new(Config::with_cases(24));
        runner
            .run(&"[a-z][a-z0-9_-]{2,12}", |slug| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let home = tmp.path().join("home");
                let data_dir = tmp.path().join("data");
                let ws = tmp.path().join("workspace");
                let outside = tmp.path().join("outside_secret");
                fs::create_dir_all(&data_dir).expect("data");
                fs::create_dir_all(&outside).expect("outside");
                fs::write(outside.join("SKILL.md"), "---\nname: leak\n---\nsecret")
                    .expect("secret");

                let good_dir = ws.join(".agents").join("skills").join(&slug);
                fs::create_dir_all(&good_dir).expect("good_dir");
                fs::write(
                    good_dir.join("SKILL.md"),
                    format!("---\nname: {slug}\ndescription: \"Skill for {slug}\"\n---\n# Body\n"),
                )
                .expect("write good skill");

                #[cfg(unix)]
                {
                    let escape_dir = ws
                        .join(".agents")
                        .join("skills")
                        .join(format!("{slug}-esc"));
                    fs::create_dir_all(&escape_dir).expect("escape_dir");
                    std::os::unix::fs::symlink(
                        outside.join("SKILL.md"),
                        escape_dir.join("SKILL.md"),
                    )
                    .expect("symlink");
                }

                let found = discover_portable_skills_with_home(&data_dir, Some(&home), Some(&ws));
                assert_eq!(
                    found.items.len(),
                    1,
                    "only the non-escaping skill must be admitted"
                );
                assert_eq!(found.items[0].name, slug);
                assert_eq!(found.items[0].scope, "workspace");
                assert_eq!(found.items[0].description, format!("Skill for {slug}"));
                assert_eq!(found.skill_files.len(), 1);
                assert_eq!(found.skill_roots.len(), 1);

                // Workspace > user precedence on same skill name, while distinct user skill still loads.
                let user_dup = home.join(".agents").join("skills").join(&slug);
                let user_only = home
                    .join(".agents")
                    .join("skills")
                    .join(format!("u-{slug}"));
                fs::create_dir_all(&user_dup).expect("user_dup");
                fs::create_dir_all(&user_only).expect("user_only");
                fs::write(
                    user_dup.join("SKILL.md"),
                    format!("---\nname: {slug}\ndescription: \"User shadow\"\n---\n# Shadow\n"),
                )
                .expect("write user dup");
                fs::write(
                    user_only.join("SKILL.md"),
                    format!("---\nname: u-{slug}\ndescription: \"User only\"\n---\n# User\n"),
                )
                .expect("write user only");
                let merged = discover_portable_skills_with_home(&data_dir, Some(&home), Some(&ws));
                assert_eq!(merged.items.len(), 2);
                let ws_entry = merged
                    .items
                    .iter()
                    .find(|i| i.name == slug)
                    .expect("workspace skill");
                assert_eq!(ws_entry.scope, "workspace");
                assert_eq!(ws_entry.description, format!("Skill for {slug}"));
                let user_entry = merged
                    .items
                    .iter()
                    .find(|i| i.name == format!("u-{slug}"))
                    .expect("user-only skill");
                assert_eq!(user_entry.scope, "user");

                // Root symlink escape: `.agents/skills` symlinked to outside directory must be rejected.
                #[cfg(unix)]
                {
                    let hostile_ws = tmp.path().join(format!("hostile-{slug}"));
                    fs::create_dir_all(hostile_ws.join(".agents")).expect("hostile .agents");
                    let outside_skills = tmp.path().join(format!("outside-root-{slug}"));
                    fs::create_dir_all(outside_skills.join("stolen")).expect("outside_skills");
                    fs::write(
                        outside_skills.join("stolen").join("SKILL.md"),
                        "---\nname: stolen\n---\nsecret",
                    )
                    .expect("write stolen");
                    std::os::unix::fs::symlink(
                        &outside_skills,
                        hostile_ws.join(".agents").join("skills"),
                    )
                    .expect("symlink root");
                    let leaked =
                        discover_portable_skills_with_home(&data_dir, None, Some(&hostile_ws));
                    assert!(
                        leaked.items.is_empty(),
                        "symlinked .agents/skills root must never admit external directories"
                    );
                }
                Ok(())
            })
            .expect("proptest portable skills");
    }
}
