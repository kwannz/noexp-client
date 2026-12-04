//! Command declarations, chat domain: conversations, branches, compaction, runs, tags and the per-conversation message queue.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

use std::sync::Arc;

command_domain! { "chat";
    blocking "list_conversations", ListConversations { query } => |ctx| ctx.list_conversations(query.as_deref())?;
    direct "create_conversation", CreateConversation { title, active_model, skill_id, workspace_root } => |ctx| match workspace_root.as_deref() {
        Some(root) => ctx.create_conversation_in_workspace(title, active_model, skill_id, root)?,
        None => ctx.create_conversation(title, active_model, skill_id)?,
    };
    direct "rename_conversation", RenameConversation { conversation_id, title } => |ctx| ctx.rename_conversation(&conversation_id, &title)?;
    direct "update_conversation_model", UpdateConversationModel { conversation_id, model } => |ctx| ctx.update_conversation_model(&conversation_id, &model)?;
    direct "update_conversation_skill", UpdateConversationSkill { conversation_id, skill_id } => |ctx| ctx.update_conversation_skill(&conversation_id, skill_id.as_deref())?;
    direct "compact_conversation", CompactConversation { conversation_id, instructions } => |ctx, sink| ctx.compact_conversation(&conversation_id, instructions.as_deref(), Arc::clone(&sink)).await?;
    direct "cancel_compaction", CancelCompaction { conversation_id } => |ctx| ctx.cancel_compaction(&conversation_id);
    direct "delete_conversation", DeleteConversation { conversation_id } => |ctx| ctx.delete_conversation(&conversation_id).await?;
    blocking "get_conversation_tree", GetConversationTree { conversation_id } => |ctx| ctx.get_conversation_tree(&conversation_id)?;
    blocking "save_conversation_draft", SaveConversationDraft { conversation_id, text, expected_revision } => |ctx| ctx.store.save_conversation_draft(&conversation_id, &text, expected_revision)?;
    blocking "switch_branch", SwitchBranch { conversation_id, parent_id, child_id } => |ctx| ctx.switch_branch(&conversation_id, &parent_id, &child_id)?;
    blocking "fork_conversation", ForkConversation { conversation_id, from_message_id } => |ctx| ctx.fork_conversation(&conversation_id, from_message_id.as_deref())?;
    direct "set_message_muted", SetMessageMuted { conversation_id, message_id, muted } => |ctx| ctx.set_message_muted(&conversation_id, &message_id, muted)?;
    blocking "get_token_budget", GetTokenBudget { conversation_id } => |ctx| ctx.get_token_budget(&conversation_id)?;
    direct "list_compaction_segments", ListCompactionSegments { conversation_id } => |ctx| ctx.list_compaction_segments(&conversation_id)?;
    direct "restore_compacted_segment", RestoreCompactedSegment { conversation_id, segment_id } => |ctx| ctx.restore_compacted_segment(&conversation_id, &segment_id)?;
    direct "fetch_stored_output", FetchStoredOutput { ref_id, conversation_id } => |ctx| ctx.fetch_stored_output(&ref_id, conversation_id.as_deref())?;
    direct "enhance_prompt", EnhancePrompt { raw_prompt, skill_id, model_id } => |ctx| ctx.enhance_prompt(&raw_prompt, skill_id.as_deref(), model_id.as_deref()).await?;
    direct "send_message", SendMessage { req } => |ctx, sink| ctx.send_message(req, Arc::clone(&sink))?;
    direct "retry_message_with_model", RetryMessageWithModel { req } => |ctx, sink| ctx.retry_message_with_model(req, Arc::clone(&sink))?;
    direct "cancel_run", CancelRun { run_id } => |ctx| ctx.cancel_run(&run_id);
    direct "update_conversation_tags", UpdateConversationTags { conversation_id, tags } => |ctx| ctx.update_conversation_tags(&conversation_id, &tags)?;
    direct "list_queued_messages", ListQueuedMessages { conversation_id } => |ctx| ctx.list_queued_messages(&conversation_id)?;
    direct "enqueue_message", EnqueueMessage { conversation_id, content, attachments } => |ctx, sink| ctx.enqueue_message(&conversation_id, &content, &attachments, sink)?;
    direct "update_queued_message", UpdateQueuedMessage { message_id, content } => |ctx, sink| ctx.update_queued_message(&message_id, &content, sink)?;
    direct "delete_queued_message", DeleteQueuedMessage { message_id } => |ctx, sink| ctx.delete_queued_message(&message_id, sink)?;
    direct "resume_message_queue", ResumeMessageQueue { conversation_id } => |ctx, sink| ctx.resume_message_queue(&conversation_id, sink)?;
    direct "inject_run_message", InjectRunMessage { conversation_id, run_id, content, queued_message_id } => |ctx, sink| crate::command_registry::UntypedJson(ctx.inject_run_message(&conversation_id, run_id.as_deref(), content, queued_message_id.as_deref(), sink).await?);
}
