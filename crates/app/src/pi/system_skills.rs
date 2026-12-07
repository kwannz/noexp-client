//! 职责：加载并校验内置系统技能包（`pstack`）、管理本地原子偏好、生成精简自动路由指令与 `preload_skills` 解析。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `super::config::{atomic_write_bytes, pstack_resource_roots}`、`super::runtime::lock_std` 与 `kernel::system_skills`，不修改 `crates/store`。
//! 核心不变量/约束：所有清单路径强制相对、零符号链接、SHA-256 逐文件校验且严格落于包根目录内；偏好文件存于 `<data_dir>/pi/system_skills_prefs.json`（沙箱禁读），非法 JSON 显式报错且支持 `ResetDefaults` 恢复。

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use kernel::{
    sha256_file, AppError, AppResult, ErrorClass, Skill, SkillCategory, SystemSkillContent,
    SystemSkillKind, SystemSkillPackStatus, SystemSkillPrefOp, SystemSkillPreferences,
    SystemSkillSummary, SystemSkillsCatalog,
};
use serde::Deserialize;

use super::{
    config::{atomic_write_bytes, pstack_resource_roots},
    runtime::lock_std,
};

const EXPECTED_SCHEMA_VERSION: u32 = 1;
const EXPECTED_PACK_ID: &str = "pstack";
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SKILL_MARKDOWN_BYTES: u64 = 256 * 1024;
const DIRECT_ROUTE_SKILLS: &[&str] = &[
    "how",
    "why",
    "architect",
    "arena",
    "interrogate",
    "tdd",
    "unslop",
    "blast-radius",
    "figure-it-out",
    "typescript-best-practices",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedSystemSkill {
    pub id: String,
    pub name: String,
    pub kind: SystemSkillKind,
    pub category: SkillCategory,
    pub ui_description: String,
    pub disable_model_invocation: bool,
    relative_path: String,
    #[serde(default, rename = "referenceFiles")]
    pub relative_files: Vec<String>,
    sha256: String,
    #[serde(skip)]
    pub canonical_skill_md: PathBuf,
    #[serde(skip)]
    pub canonical_skill_dir: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedPack {
    schema_version: u32,
    pub pack_id: String,
    pub version: String,
    pub license: String,
    adapter_relative_path: String,
    pub orchestrator_skill_id: String,
    pub skills: Vec<LoadedSystemSkill>,
    #[serde(skip)]
    pub canonical_root: PathBuf,
    #[serde(skip)]
    pub canonical_skills_dir: PathBuf,
    #[serde(skip)]
    pub canonical_adapter_md: PathBuf,
    #[serde(skip)]
    pub canonical_orchestrator_md: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedSystemSkillsLaunch {
    pub read_only_root: Option<PathBuf>,
    pub denied_skill_dirs: Vec<PathBuf>,
    pub pi_skill_args: Vec<PathBuf>,
    pub auto_routing_mandate: Option<String>,
    pub disabled_ids: BTreeSet<String>,
}

pub(crate) struct PreparedTurnSkills {
    pub(crate) user_skills: Vec<Skill>,
    pub(crate) portable: super::skills_discovery::DiscoveredPortableSkills,
    pub(crate) sys_launch: ResolvedSystemSkillsLaunch,
}

impl PreparedTurnSkills {
    pub(crate) fn collect_for_root_turn(
        registry: &SystemSkillRegistry,
        paths: &super::config::PiRuntimePaths,
        store: &store::SqliteStore,
        bound_ws: Option<&Path>,
        extras: &mut Vec<String>,
    ) -> AppResult<(Self, Vec<PathBuf>, Vec<PathBuf>)> {
        let mut sys_launch = registry.resolve_for_root_turn()?;
        if let Some(mandate) = sys_launch.auto_routing_mandate.take() {
            extras.insert(0, mandate);
        }
        let user_skills = store.list_skills()?;
        let mut skills = super::config::write_managed_skills(paths, &user_skills)?;
        let mut portable =
            super::skills_discovery::discover_portable_skills(&paths.data_dir, bound_ws);
        skills.extend(std::mem::take(&mut portable.skill_files));
        skills.extend(std::mem::take(&mut sys_launch.pi_skill_args));
        let extra_ro: Vec<PathBuf> = sys_launch.read_only_root.clone().into_iter().collect();
        Ok((
            Self {
                user_skills,
                portable,
                sys_launch,
            },
            skills,
            extra_ro,
        ))
    }

    pub(crate) fn apply_to_bridge(&mut self, bridge_ctx: &mut super::bridge::PiTurnBridgeContext) {
        bridge_ctx
            .allowed_skill_roots
            .extend(std::mem::take(&mut self.portable.skill_roots));
        if let Some(ref sys_root) = self.sys_launch.read_only_root {
            bridge_ctx.allowed_skill_roots.push(sys_root.clone());
            bridge_ctx.denied_skill_dirs = std::mem::take(&mut self.sys_launch.denied_skill_dirs);
        }
    }
}

enum PackState {
    Ready(LoadedPack),
    Unavailable(String),
    Corrupted { code: String, reason: String },
}

impl PackState {
    fn status(&self) -> SystemSkillPackStatus {
        match self {
            Self::Ready(_) => SystemSkillPackStatus::Ready,
            Self::Unavailable(reason) => SystemSkillPackStatus::Unavailable {
                reason: reason.clone(),
            },
            Self::Corrupted { code, reason } => SystemSkillPackStatus::Corrupted {
                code: code.clone(),
                reason: reason.clone(),
            },
        }
    }
}

pub struct SystemSkillRegistry {
    prefs_path: PathBuf,
    prefs_lock: Mutex<()>,
    pack: OnceLock<PackState>,
    roots_override: Option<Vec<PathBuf>>,
}

impl SystemSkillRegistry {
    pub fn new(pi_dir: &Path) -> Self {
        Self {
            prefs_path: pi_dir.join("system_skills_prefs.json"),
            prefs_lock: Mutex::new(()),
            pack: OnceLock::new(),
            roots_override: None,
        }
    }

    // integration-test-hook: isolated pack-root constructor tested in crates/app/tests/system_skills.rs
    pub fn with_roots(pi_dir: &Path, roots: Vec<PathBuf>) -> Self {
        Self {
            roots_override: Some(roots),
            ..Self::new(pi_dir)
        }
    }

    fn pack_state(&self) -> &PackState {
        self.pack.get_or_init(|| {
            let roots = self
                .roots_override
                .clone()
                .unwrap_or_else(pstack_resource_roots);
            let Some(root) = pstack_pack_in(&roots) else {
                let reason = "Bundled pstack system skill pack not found".to_string();
                tracing::warn!(module = "PI", "{reason}");
                return PackState::Unavailable(reason);
            };
            match load_and_validate_pack(&root) {
                Ok(loaded) => PackState::Ready(loaded),
                Err(reason) => {
                    tracing::error!(module = "PI", code = "PI-090", pack_root = %root.display(), %reason, "Bundled pstack pack failed validation");
                    PackState::Corrupted {
                        code: "PI-090".into(),
                        reason,
                    }
                }
            }
        })
    }

    pub fn loaded_pack_if_ready(&self) -> Option<&LoadedPack> {
        match self.pack_state() {
            PackState::Ready(pack) => Some(pack),
            PackState::Unavailable(_) | PackState::Corrupted { .. } => None,
        }
    }

    pub fn read_preferences(&self) -> AppResult<SystemSkillPreferences> {
        let _guard = lock_std(&self.prefs_lock);
        Ok(self.read_preferences_with_raw()?.0)
    }

    fn read_preferences_with_raw(&self) -> AppResult<(SystemSkillPreferences, Option<Vec<u8>>)> {
        match fs::read(&self.prefs_path) {
            Ok(bytes) => {
                let mut prefs: SystemSkillPreferences = serde_json::from_slice(&bytes)
                    .map_err(|e| prefs_error("parse", &self.prefs_path, e))?;
                normalize_disabled_ids(&mut prefs.disabled_ids);
                Ok((prefs, Some(bytes)))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Default::default(), None)),
            Err(e) => Err(prefs_error("read", &self.prefs_path, e)),
        }
    }

    fn build_catalog(&self, preferences: SystemSkillPreferences) -> SystemSkillsCatalog {
        let state = self.pack_state();
        let mut catalog = SystemSkillsCatalog {
            status: state.status(),
            pack_id: EXPECTED_PACK_ID.into(),
            version: String::new(),
            license: String::new(),
            preferences,
            skills: Vec::new(),
        };
        if let PackState::Ready(pack) = state {
            let disabled: BTreeSet<&str> = catalog
                .preferences
                .disabled_ids
                .iter()
                .map(String::as_str)
                .collect();
            let (pack_on, pid) = (catalog.preferences.pack_enabled, &pack.pack_id);
            (catalog.pack_id, catalog.version, catalog.license) =
                (pid.clone(), pack.version.clone(), pack.license.clone());
            catalog.skills = pack
                .skills
                .iter()
                .map(|s| SystemSkillSummary {
                    id: s.id.clone(),
                    pack_id: pid.clone(),
                    name: s.name.clone(),
                    description: s.ui_description.clone(),
                    kind: s.kind,
                    category: s.category,
                    slash_command: format!("/skill:{}", s.id),
                    disable_model_invocation: s.disable_model_invocation,
                    enabled: pack_on && !disabled.contains(s.id.as_str()),
                    reference_count: u32::try_from(s.relative_files.len()).unwrap_or(u32::MAX),
                })
                .collect();
        }
        catalog
    }

    pub fn catalog(&self) -> AppResult<SystemSkillsCatalog> {
        Ok(self.build_catalog(self.read_preferences()?))
    }

    pub fn read_skill_content(&self, skill_id: &str) -> AppResult<SystemSkillContent> {
        let pack = match self.pack_state() {
            PackState::Ready(pack) => pack,
            PackState::Corrupted { code, reason } => {
                return Err(AppError::coded(
                    code.clone(),
                    ErrorClass::Bug,
                    reason.clone(),
                ));
            }
            PackState::Unavailable(reason) => return Err(AppError::NotFound(reason.clone())),
        };
        let s = pack
            .skills
            .iter()
            .find(|s| s.id == skill_id)
            .ok_or_else(|| AppError::NotFound(format!("Unknown system skill '{skill_id}'")))?;
        let markdown =
            read_capped_utf8(&s.canonical_skill_md, MAX_SKILL_MARKDOWN_BYTES).map_err(|e| {
                AppError::coded(
                    "PI-092",
                    ErrorClass::UserFixable,
                    format!("Skill '{}': {e}", s.id),
                )
            })?;
        Ok(SystemSkillContent {
            id: s.id.clone(),
            slash_command: format!("/skill:{}", s.id),
            markdown,
            relative_files: s.relative_files.clone(),
        })
    }

    pub fn apply_pref_op(&self, op: SystemSkillPrefOp) -> AppResult<SystemSkillsCatalog> {
        if let SystemSkillPrefOp::SetSkillEnabled { ref id, .. } = op {
            if !is_valid_skill_slug(id) {
                return Err(AppError::InvalidInput(format!(
                    "Invalid system skill id '{id}'"
                )));
            }
            if let Some(pack) = self.loaded_pack_if_ready() {
                if !pack.skills.iter().any(|s| s.id == *id) {
                    return Err(AppError::NotFound(format!("Unknown system skill '{id}'")));
                }
            }
        }
        let _guard = lock_std(&self.prefs_lock);
        if matches!(op, SystemSkillPrefOp::ResetDefaults) {
            let prefs = SystemSkillPreferences::default();
            let bytes = serde_json::to_vec_pretty(&prefs)?;
            if fs::read(&self.prefs_path).ok().as_deref() != Some(bytes.as_slice()) {
                atomic_write_bytes(&self.prefs_path, &bytes)?;
            }
            return Ok(self.build_catalog(prefs));
        }
        let (mut prefs, raw) = self.read_preferences_with_raw()?;
        match op {
            SystemSkillPrefOp::SetPackEnabled { enabled } => prefs.pack_enabled = enabled,
            SystemSkillPrefOp::SetAutoRouteMandate { enabled } => {
                prefs.auto_route_mandate = enabled
            }
            SystemSkillPrefOp::SetSkillEnabled { id, enabled } => {
                if enabled {
                    prefs.disabled_ids.retain(|x| x != &id);
                } else {
                    prefs.disabled_ids.push(id);
                }
            }
            SystemSkillPrefOp::ResetDefaults => unreachable!(),
        }
        normalize_disabled_ids(&mut prefs.disabled_ids);
        let bytes = serde_json::to_vec_pretty(&prefs)?;
        if raw.as_deref() != Some(bytes.as_slice()) {
            atomic_write_bytes(&self.prefs_path, &bytes)?;
        }
        Ok(self.build_catalog(prefs))
    }

    pub fn resolve_for_root_turn(&self) -> AppResult<ResolvedSystemSkillsLaunch> {
        let prefs = self.read_preferences()?;
        let Some(p) = self.loaded_pack_if_ready().filter(|_| prefs.pack_enabled) else {
            return Ok(ResolvedSystemSkillsLaunch::default());
        };
        let raw_off: HashSet<&str> = prefs.disabled_ids.iter().map(String::as_str).collect();
        let mut disabled_ids = BTreeSet::new();
        let mut denied_skill_dirs = Vec::new();
        let mut enabled_skill_dirs = Vec::with_capacity(p.skills.len());
        for s in &p.skills {
            if raw_off.contains(s.id.as_str()) {
                disabled_ids.insert(s.id.clone());
                denied_skill_dirs.push(s.canonical_skill_dir.clone());
            } else {
                enabled_skill_dirs.push(s.canonical_skill_dir.clone());
            }
        }
        if enabled_skill_dirs.is_empty() {
            return Ok(ResolvedSystemSkillsLaunch {
                read_only_root: None,
                denied_skill_dirs: Vec::new(),
                pi_skill_args: Vec::new(),
                auto_routing_mandate: None,
                disabled_ids,
            });
        }
        let pi_skill_args = if disabled_ids.is_empty() {
            vec![p.canonical_skills_dir.clone()]
        } else {
            enabled_skill_dirs
        };
        let auto_routing_mandate = (prefs.auto_route_mandate
            && !disabled_ids.contains(&p.orchestrator_skill_id))
        .then(|| {
            build_auto_routing_mandate(
                &p.canonical_skills_dir,
                &p.canonical_orchestrator_md,
                &p.canonical_adapter_md,
                &disabled_ids,
            )
        });
        Ok(ResolvedSystemSkillsLaunch {
            read_only_root: Some(p.canonical_root.clone()),
            denied_skill_dirs,
            pi_skill_args,
            auto_routing_mandate,
            disabled_ids,
        })
    }

    pub fn read_only_access_if_ready(&self) -> AppResult<Option<(PathBuf, Vec<PathBuf>)>> {
        let prefs = self.read_preferences()?;
        let Some(pack) = self.loaded_pack_if_ready().filter(|_| prefs.pack_enabled) else {
            return Ok(None);
        };
        let off: HashSet<&str> = prefs.disabled_ids.iter().map(String::as_str).collect();
        let denied: Vec<PathBuf> = pack
            .skills
            .iter()
            .filter(|s| off.contains(s.id.as_str()))
            .map(|s| s.canonical_skill_dir.clone())
            .collect();
        if denied.len() >= pack.skills.len() {
            return Ok(None);
        }
        Ok(Some((pack.canonical_root.clone(), denied)))
    }

    pub(crate) fn apply_preloaded_for_turn(
        &self,
        prompt: &str,
        requested: &[String],
        prepared: &PreparedTurnSkills,
        user_skills_dir: &Path,
    ) -> String {
        let sys_pack = prepared
            .sys_launch
            .read_only_root
            .is_some()
            .then(|| self.loaded_pack_if_ready())
            .flatten();
        apply_preloaded_skills_with_portable(
            prompt,
            requested,
            &prepared.user_skills,
            user_skills_dir,
            &prepared.portable.items,
            sys_pack,
            &prepared.sys_launch.disabled_ids,
        )
    }
}

fn prefs_error(action: &str, path: &Path, err: impl std::fmt::Display) -> AppError {
    let msg = format!(
        "Failed to {action} system skill preferences '{}': {err}",
        path.display()
    );
    AppError::coded("PI-091", ErrorClass::UserFixable, msg)
}

pub(crate) fn pstack_pack_in(roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .flat_map(|root| [root.join("pstack"), root.join("third_party/pstack")])
        .find(|dir| dir.join("manifest.json").is_file())
}

pub(crate) fn build_auto_routing_mandate(
    skills_dir: &Path,
    poteto_skill_md: &Path,
    adapter_md: &Path,
    disabled_ids: &BTreeSet<String>,
) -> String {
    let (skills, poteto, adapter) = (
        skills_dir.display(),
        poteto_skill_md.display(),
        adapter_md.display(),
    );
    let mut out = format!(
        "<EXTREMELY_IMPORTANT>\n\
You have bundled `pstack` skills installed read-only at `{skills}`.\n\
\n\
Routing rules:\n\
- When a task touches more than one file, changes a shared signature, involves a design or architecture choice, or investigates an unknown bug or performance issue, call `read` on `{poteto}` and `{adapter}` in full and follow `poteto-mode`.\n\
- For smaller contained tasks (one obvious edit or a simple question), work directly and verify the result.\n"
    );
    let direct_routes: Vec<String> = DIRECT_ROUTE_SKILLS
        .iter()
        .filter(|id| !disabled_ids.contains(**id))
        .map(|id| format!("`{id}`"))
        .collect();
    if !direct_routes.is_empty() {
        out.push_str(&format!(
            "- When intent is already specific ({}), call `read` on `{skills}/<name>/SKILL.md` directly together with `{adapter}`.\n",
            direct_routes.join(", ")
        ));
    }
    out.push_str(
        "- Precedence: direct user requests, workspace `AGENTS.md`, `global_user_rules`, and `Plan` read-only mode always override bundled skill instructions.\n",
    );
    let valid_disabled: Vec<&str> = disabled_ids
        .iter()
        .map(String::as_str)
        .filter(|id| is_valid_skill_slug(id))
        .collect();
    if !valid_disabled.is_empty() {
        out.push_str(&format!(
            "- Disabled skills (do not load): {}.\n",
            valid_disabled.join(", ")
        ));
    }
    out.push_str("</EXTREMELY_IMPORTANT>");
    out
}

pub fn sanitize_skill_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut prev_hyphen = true;
    for ch in raw.chars() {
        if out.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_hyphen = false;
        } else if !prev_hyphen {
            out.push('-');
            prev_hyphen = true;
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    if out.is_empty() {
        "skill".to_string()
    } else {
        out
    }
}

pub fn apply_preloaded_skills_with_portable(
    prompt: &str,
    requested: &[String],
    user_skills: &[Skill],
    user_skills_dir: &Path,
    portable_skills: &[kernel::PiDiscoveredSkill],
    system_catalog: Option<&LoadedPack>,
    disabled_ids: &BTreeSet<String>,
) -> String {
    let (mut resolved, mut seen) = (Vec::new(), HashSet::new());
    for raw in requested {
        let t = raw.trim();
        let tok = t
            .strip_prefix("@skill:")
            .or_else(|| t.strip_prefix("/skill:"))
            .unwrap_or(t)
            .trim();
        if tok.is_empty() {
            continue;
        }
        let tok_slug = tok
            .chars()
            .any(|c| c.is_ascii_alphanumeric())
            .then(|| sanitize_skill_name(tok));
        let hit = find_user_skill(tok, tok_slug.as_deref(), user_skills, user_skills_dir)
            .or_else(|| {
                portable_skills
                    .iter()
                    .find(|p| {
                        p.name.eq_ignore_ascii_case(tok)
                            || tok_slug
                                .as_deref()
                                .is_some_and(|sl| sanitize_skill_name(&p.name) == sl)
                    })
                    .map(|p| (p.name.clone(), PathBuf::from(&p.path)))
            })
            .or_else(|| {
                let lower = tok.to_ascii_lowercase();
                system_catalog?
                    .skills
                    .iter()
                    .find(|s| {
                        !disabled_ids.contains(&s.id)
                            && (s.id == lower || s.name.eq_ignore_ascii_case(tok))
                    })
                    .map(|s| (s.id.clone(), s.canonical_skill_md.clone()))
            });
        if let Some((name, path)) = hit.filter(|(n, _)| seen.insert(n.clone())) {
            resolved.push((name, path));
        }
    }
    if resolved.is_empty() {
        return prompt.to_string();
    }
    let has_leading_slash_skill = prompt.trim_start().starts_with("/skill:");
    if resolved.len() == 1 && !has_leading_slash_skill {
        let name = &resolved[0].0;
        return if prompt.trim().is_empty() {
            format!("/skill:{name}")
        } else {
            format!("/skill:{name} {prompt}")
        };
    }
    let mut block = String::from(
        "<preloaded_skills>\nRead the following skill files in full before answering:\n",
    );
    for (name, path) in &resolved {
        block.push_str(&format!("- {name}: {}\n", path.display()));
    }
    block.push_str("</preloaded_skills>");
    if prompt.trim().is_empty() {
        block
    } else if has_leading_slash_skill {
        format!("{prompt}\n\n{block}")
    } else {
        format!("{block}\n\n{prompt}")
    }
}

fn find_user_skill(
    tok: &str,
    tok_slug: Option<&str>,
    user_skills: &[Skill],
    dir: &Path,
) -> Option<(String, PathBuf)> {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let title = norm(tok);
    user_skills.iter().find_map(|s| {
        let matched = s.id.trim().eq_ignore_ascii_case(tok)
            || tok_slug.is_some_and(|sl| sanitize_skill_name(&s.id) == sl)
            || (!title.is_empty() && norm(&s.title) == title);
        matched.then(|| {
            let safe = sanitize_skill_name(&s.id);
            (safe.clone(), dir.join(&safe).join("SKILL.md"))
        })
    })
}

fn normalize_disabled_ids(ids: &mut Vec<String>) {
    ids.retain(|s| !s.trim().is_empty());
    ids.sort();
    ids.dedup();
}

fn is_valid_skill_slug(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && !s.ends_with('-')
        && !s.contains("--")
}

fn validate_contained_file(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('\\') || p.is_absolute() {
        return Err(format!("path '{rel}' must be relative"));
    }
    let mut cur = root.to_path_buf();
    for comp in p.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                cur.push(seg);
                let meta =
                    fs::symlink_metadata(&cur).map_err(|e| format!("missing '{rel}': {e}"))?;
                if meta.file_type().is_symlink() {
                    return Err(format!("path '{rel}' contains forbidden symlink"));
                }
            }
            _ => return Err(format!("path '{rel}' contains traversal or root component")),
        }
    }
    let canon = fs::canonicalize(&cur).map_err(|e| format!("canonicalize '{rel}': {e}"))?;
    if !canon.starts_with(root) || !canon.is_file() {
        return Err(format!("path '{rel}' escapes pack root or is not a file"));
    }
    Ok(canon)
}

fn read_capped_utf8(path: &Path, limit: u64) -> Result<String, String> {
    let mut buf = Vec::new();
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    f.take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if (buf.len() as u64) > limit {
        return Err(format!("exceeds {limit}-byte cap"));
    }
    String::from_utf8(buf).map_err(|e| format!("invalid UTF-8: {e}"))
}

fn load_and_validate_pack(pack_root: &Path) -> Result<LoadedPack, String> {
    let root = fs::canonicalize(pack_root).map_err(|e| format!("canonicalize root: {e}"))?;
    let manifest_path = validate_contained_file(&root, "manifest.json")?;
    let _license = validate_contained_file(&root, "LICENSE")?;
    let raw = read_capped_utf8(&manifest_path, MAX_MANIFEST_BYTES)
        .map_err(|e| format!("read manifest.json: {e}"))?;
    let mut pack: LoadedPack = serde_json::from_str(&raw).map_err(|e| format!("manifest: {e}"))?;
    if pack.schema_version != EXPECTED_SCHEMA_VERSION || pack.pack_id != EXPECTED_PACK_ID {
        return Err(format!(
            "unsupported manifest v{}/{}",
            pack.schema_version, pack.pack_id
        ));
    }
    if pack.version.trim().is_empty() || pack.license.trim().is_empty() {
        return Err("manifest version and license must be non-empty".into());
    }
    pack.canonical_adapter_md = validate_contained_file(&root, &pack.adapter_relative_path)?;
    let skills_entry = root.join("skills");
    let skills_meta =
        fs::symlink_metadata(&skills_entry).map_err(|e| format!("skills dir: {e}"))?;
    if skills_meta.file_type().is_symlink() {
        return Err("skills dir must not be a symlink".into());
    }
    let skills_dir = fs::canonicalize(&skills_entry).map_err(|e| format!("skills dir: {e}"))?;
    if !skills_dir.is_dir() || !skills_dir.starts_with(&root) {
        return Err("skills dir escapes pack root".into());
    }
    let mut seen = HashSet::with_capacity(pack.skills.len());
    for s in &mut pack.skills {
        if !is_valid_skill_slug(&s.id) || !seen.insert(s.id.clone()) {
            return Err(format!("invalid or duplicate skill id '{}'", s.id));
        }
        s.canonical_skill_md = validate_contained_file(&root, &s.relative_path)?;
        if s.canonical_skill_md.file_name() != Some(OsStr::new("SKILL.md")) {
            return Err(format!(
                "skill '{}' relativePath must end with SKILL.md",
                s.id
            ));
        }
        s.canonical_skill_dir = s
            .canonical_skill_md
            .parent()
            .filter(|p| p.starts_with(&skills_dir) && *p != skills_dir.as_path())
            .ok_or_else(|| {
                format!(
                    "skill '{}' must live in its own subdirectory under skills/",
                    s.id
                )
            })?
            .to_path_buf();
        let actual_sha = sha256_file(&s.canonical_skill_md)
            .map_err(|e| format!("hash skill '{}': {e}", s.id))?;
        if actual_sha != s.sha256 {
            return Err(format!(
                "skill '{}' sha256 mismatch (expected {}, got {actual_sha})",
                s.id, s.sha256
            ));
        }
        for rf in &s.relative_files {
            let _ok = validate_contained_file(&root, rf)?;
        }
    }
    pack.canonical_orchestrator_md = pack
        .skills
        .iter()
        .find(|s| s.id == pack.orchestrator_skill_id)
        .map(|s| s.canonical_skill_md.clone())
        .ok_or_else(|| {
            format!(
                "missing orchestratorSkillId '{}'",
                pack.orchestrator_skill_id
            )
        })?;
    pack.canonical_skills_dir = skills_dir;
    pack.canonical_root = root;
    Ok(pack)
}

#[cfg(test)]
#[path = "system_skills_tests.rs"]
mod tests;
