//! Command declarations, account domain: the NOEXP account status, sign-in and gateway pages.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "account";
    direct "noexp_account_status", NoexpAccountStatus {} => |ctx| ctx.noexp_account_status().await?;
    direct "noexp_sign_in_start", NoexpSignInStart { device_name, callback_copy } => |ctx, sink, source| ctx.noexp_sign_in_start(&device_name, callback_copy, source, sink).await?, loopback_peer_only;
    direct "noexp_sign_in_cancel", NoexpSignInCancel { login_id } => |ctx| ctx.noexp_sign_in_cancel(&login_id)?, loopback_peer_only;
    direct "noexp_sign_in_open", NoexpSignInOpen { login_id } => |ctx| ctx.noexp_sign_in_open(&login_id).await?, desktop_only;
    direct "noexp_account_refresh", NoexpAccountRefresh {} => |ctx| ctx.noexp_account_refresh().await?, loopback_peer_only;
    direct "noexp_account_setup", NoexpAccountSetup { device_name } => |ctx| ctx.noexp_account_setup(&device_name).await?, loopback_peer_only;
    direct "noexp_sign_out", NoexpSignOut { clear_app_key } => |ctx| ctx.noexp_sign_out(clear_app_key).await?, loopback_peer_only;
    direct "open_noexp_page", OpenNoexpPage { page } => |ctx| ctx.open_noexp_page(page).await?, desktop_only;
}
