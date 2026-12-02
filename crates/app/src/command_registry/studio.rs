//! Command declarations, studio domain: local tools of the Preview studio (CREAO-09 narration).
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "studio";
    direct "check_narration_engine", CheckNarrationEngine {} => |ctx| ctx.check_narration_engine()?;
    direct "render_narration", RenderNarration { text } => |ctx| ctx.render_narration(&text).await?;
}
