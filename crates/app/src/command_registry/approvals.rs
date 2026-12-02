//! Command declarations, approvals domain: asks, conversation capabilities and permission mode, guard rules and rule exceptions.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "approvals";
    direct "resolve_ask", ResolveAsk { request_id, approved, note, decision } => |ctx, sink| ctx.resolve_ask_with_decision(&request_id, approved, note, decision, sink.as_ref())?;
    direct "list_pending_asks", ListPendingAsks {} => |ctx| ctx.list_pending_asks();
    direct "list_conversation_capabilities", ListConversationCapabilities { conversation_id } => |ctx| ctx.list_conversation_capabilities(&conversation_id)?;
    direct "revoke_conversation_capability", RevokeConversationCapability { conversation_id, capability } => |ctx| ctx.revoke_conversation_capability(&conversation_id, capability)?;
    direct "list_guard_rules", ListGuardRules {} => |ctx| ctx.list_guard_rules()?;
    direct "save_user_guard_rule", SaveUserGuardRule { rule } => |ctx| ctx.save_user_guard_rule(rule)?;
    direct "delete_user_guard_rule", DeleteUserGuardRule { rule_id } => |ctx| ctx.delete_user_guard_rule(&rule_id)?;
    direct "save_rule_exception", SaveRuleException { exception } => |ctx| ctx.save_rule_exception(exception)?;
    direct "delete_rule_exception", DeleteRuleException { exception_id } => |ctx| ctx.delete_rule_exception(&exception_id)?;
    direct "reset_guard_rules", ResetGuardRules {} => |ctx| ctx.reset_guard_rules()?;
    direct "set_conversation_permission", SetConversationPermission { conversation_id, mode } => |ctx| ctx.set_conversation_permission(&conversation_id, mode).await?;
}
