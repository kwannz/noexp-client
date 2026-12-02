//! Command declarations, account domain: the NOEXP account status and gateway pages.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "account";
    direct "noexp_account_status", NoexpAccountStatus {} => |ctx| ctx.noexp_account_status();
    direct "open_noexp_page", OpenNoexpPage { page } => |ctx| ctx.open_noexp_page(page).await?, desktop_only;
}
