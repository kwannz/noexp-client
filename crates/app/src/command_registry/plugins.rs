//! Command declarations, plugins domain: MCP plugins and their tools.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "plugins";
    direct "list_plugins", ListPlugins {} => |ctx| ctx.list_plugins()?;
    direct "register_plugin_manifest", RegisterPluginManifest { manifest } => |ctx| ctx.register_plugin_manifest(manifest)?;
    direct "approve_plugin_start", ApprovePluginStart { plugin_id } => |ctx| ctx.approve_plugin_start(&plugin_id).await?;
    direct "enable_plugin_tools", EnablePluginTools { plugin_id } => |ctx| ctx.enable_plugin_tools(&plugin_id)?;
    direct "disable_plugin", DisablePlugin { plugin_id } => |ctx| ctx.disable_plugin(&plugin_id).await?;
    direct "delete_plugin", DeletePlugin { plugin_id } => |ctx| ctx.delete_plugin(&plugin_id).await?;
    direct "set_plugin_tool_auto_approve", SetPluginToolAutoApprove { plugin_id, tool_name, auto_approve } => |ctx| ctx.set_plugin_tool_auto_approve(&plugin_id, &tool_name, auto_approve)?;
}
