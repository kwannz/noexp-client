//! Command declarations, skills domain: skills.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "skills";
    direct "list_skills", ListSkills {} => |ctx| ctx.list_skills()?;
    direct "save_skill", SaveSkill { skill } => |ctx| ctx.save_skill(skill)?;
    direct "delete_skill", DeleteSkill { skill_id } => |ctx| ctx.delete_skill(&skill_id)?;
    direct "export_skills", ExportSkills {} => |ctx| ctx.list_skills()?;
    direct "import_skills", ImportSkills { skills } => |ctx| ctx.import_skills(skills)?;
}
