//! Command declarations, browser domain: browser spaces, browser profiles and per-site permissions.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "browser";
    direct "list_browser_spaces", ListBrowserSpaces {} => |ctx| ctx.list_browser_spaces().await?;
    direct "allocate_browser_space", AllocateBrowserSpace { conversation_id, profile_id } => |ctx, sink| ctx.allocate_browser_space_with_profile(conversation_id, profile_id, sink.as_ref()).await?;
    direct "release_browser_space", ReleaseBrowserSpace { space_id } => |ctx| ctx.release_browser_space(&space_id).await?;
    direct "pick_browser_element", PickBrowserElement { space_id } => |ctx| crate::command_registry::UntypedJson(ctx.pick_browser_element(&space_id).await?);
    direct "execute_browser_script", ExecuteBrowserScript { req } => |ctx, sink| ctx.execute_browser_script(req, sink.as_ref()).await?;
    direct "list_browser_profiles", ListBrowserProfiles {} => |ctx| ctx.list_browser_profiles().await?;
    direct "cancel_browser_exec", CancelBrowserExec { space_id } => |ctx| ctx.cancel_browser_exec(&space_id).await?;
    direct "list_site_permissions", ListSitePermissions { conversation_id } => |ctx| ctx.list_site_permissions(&conversation_id)?;
    direct "revoke_site_permission", RevokeSitePermission { conversation_id, origin } => |ctx| ctx.revoke_site_permission(&conversation_id, &origin)?;
}
