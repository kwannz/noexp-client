//! Command declarations, group domain: multi-bot group chat and Prompt Fanout.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

use std::sync::Arc;

command_domain! { "group";
    blocking "list_group_bots", ListGroupBots { conversation_id } => |ctx| ctx.list_group_bots(&conversation_id)?;
    direct "save_group_bots", SaveGroupBots { conversation_id, bots } => |ctx| ctx.save_group_bots(&conversation_id, bots).await?;
    direct "send_group_message", SendGroupMessage { req } => |ctx, sink| ctx.send_group_message(req, Arc::clone(&sink))?;
    direct "cancel_group_round", CancelGroupRound { round_id } => |ctx| ctx.cancel_group_round(&round_id);
    direct "start_prompt_fanout", StartPromptFanout { conversation_id, prompt, targets } => |ctx, sink| ctx.start_prompt_fanout(&conversation_id, &prompt, &targets, sink).await?;
    direct "get_fanout_session", GetFanoutSession { session_id, conversation_id } => |ctx| ctx.get_fanout_session(session_id.as_deref(), conversation_id.as_deref())?;
    direct "merge_fanout_branch", MergeFanoutBranch { session_id, branch_id } => |ctx, sink| ctx.merge_fanout_branch(&session_id, &branch_id, sink).await?;
    direct "discard_fanout", DiscardFanout { session_id } => |ctx, sink| ctx.discard_fanout(&session_id, sink).await?;
}
