//! Command declarations, workspace domain: workspace folders and files, git, checkpoints, managed terminal, workflow stages and hooks.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "workspace";
    direct "browse_local_directories", BrowseLocalDirectories { path } => |ctx| ctx.browse_local_directories(path.as_deref()).await?;
    direct "pick_native_folder", PickNativeFolder {} => |ctx| ctx.pick_native_folder().await?, desktop_only;
    direct "list_workspace_entries", ListWorkspaceEntries { conversation_id, rel_dir, committed } => |ctx, sink| if committed == Some(true) { ctx.list_committed_entries(&conversation_id, rel_dir.as_deref().unwrap_or("")).await? } else { ctx.list_workspace_entries(&conversation_id, rel_dir.as_deref(), sink.as_ref()).await? };
    direct "read_workspace_file", ReadWorkspaceFile { conversation_id, rel_path, committed } => |ctx, sink| if committed == Some(true) { ctx.read_committed_file(&conversation_id, &rel_path).await? } else { ctx.read_workspace_file(&conversation_id, &rel_path, sink.as_ref()).await? };
    direct "write_workspace_file", WriteWorkspaceFile { conversation_id, rel_path, content, expected_revision } => |ctx, sink| ctx.write_workspace_file(&conversation_id, &rel_path, content, expected_revision.as_deref(), sink.as_ref()).await?;
    direct "mutate_workspace_entry", MutateWorkspaceEntry { conversation_id, op, rel_path, target_rel_path, confirm_recursive } => |ctx, sink| ctx.mutate_workspace_entry(&conversation_id, op, &rel_path, target_rel_path.as_deref(), confirm_recursive == Some(true), sink.as_ref()).await?;
    direct "init_workspace_git", InitWorkspaceGit { conversation_id } => |ctx, sink| ctx.init_workspace_git(&conversation_id, sink.as_ref()).await?;
    direct "bind_workspace", BindWorkspace { conversation_id, workspace_root } => |ctx| ctx.bind_workspace(&conversation_id, workspace_root.as_deref())?;
    direct "create_workspace", CreateWorkspace { conversation_id, name } => |ctx, sink| ctx.create_workspace(&conversation_id, name.as_deref(), sink.as_ref()).await?;
    direct "reveal_workspace", RevealWorkspace { conversation_id } => |ctx| ctx.reveal_workspace(&conversation_id).await?, desktop_only;
    direct "get_workspace_status", GetWorkspaceStatus { conversation_id } => |ctx| ctx.get_workspace_status(&conversation_id).await?;
    direct "create_git_worktree", CreateGitWorktree { conversation_id, branch_name } => |ctx| ctx.create_git_worktree(&conversation_id, &branch_name).await?;
    direct "get_git_diff", GetGitDiff { conversation_id } => |ctx| ctx.get_git_diff(&conversation_id).await?;
    direct "get_structured_diff", GetStructuredDiff { conversation_id, scope, checkpoint_id } => |ctx| ctx.get_structured_diff(&conversation_id, scope.as_deref(), checkpoint_id.as_deref()).await?;
    direct "create_checkpoint", CreateCheckpoint { conversation_id, label } => |ctx| ctx.create_checkpoint(&conversation_id, &label).await?;
    direct "rollback_checkpoint", RollbackCheckpoint { conversation_id, checkpoint_id, truncate_conversation } => |ctx| ctx.rollback_checkpoint_with_options(&conversation_id, &checkpoint_id, matches!(truncate_conversation, Some(true))).await?;
    direct "revert_checkpoint_file", RevertCheckpointFile { conversation_id, checkpoint_id, file_path } => |ctx| ctx.revert_checkpoint_file(&conversation_id, &checkpoint_id, &file_path).await?;
    direct "execute_terminal_command", ExecuteTerminalCommand { req } => |ctx, sink| ctx.execute_terminal_command(req, sink).await?;
    direct "cancel_terminal_command", CancelTerminalCommand { exec_id } => |ctx| ctx.cancel_terminal_command(&exec_id).await?;
    direct "get_workflow_state", GetWorkflowState { conversation_id } => |ctx| ctx.get_workflow_state(&conversation_id)?;
    direct "save_workflow_plan", SaveWorkflowPlan { state } => |ctx| ctx.save_workflow_plan(state)?;
    direct "approve_workflow_plan", ApproveWorkflowPlan { conversation_id, expected_updated_at } => |ctx| ctx.approve_workflow_plan(&conversation_id, expected_updated_at.as_deref()).await?;
    direct "run_approved_workflow", RunApprovedWorkflow { conversation_id, expected_updated_at } => |ctx, sink| ctx.run_approved_workflow(&conversation_id, &expected_updated_at, sink)?;
    direct "advance_workflow_stage", AdvanceWorkflowStage { conversation_id, stage } => |ctx, sink| ctx.advance_workflow_stage_async(&conversation_id, stage, sink).await?;
    direct "list_workspace_hooks", ListWorkspaceHooks { conversation_id } => |ctx| ctx.list_workspace_hooks(&conversation_id)?;
    direct "approve_workspace_hooks", ApproveWorkspaceHooks { conversation_id, config_sha256 } => |ctx| ctx.approve_workspace_hooks(&conversation_id, &config_sha256)?;
    direct "generate_commit_message", GenerateCommitMessage { conversation_id, files } => |ctx| ctx.generate_commit_message(&conversation_id, &files).await?;
    direct "generate_branch_name", GenerateBranchName { conversation_id, user_message, naming_mode } => |ctx| ctx.generate_branch_name(conversation_id.as_deref(), &user_message, naming_mode.as_deref()).await?;
    direct "commit_workspace_changes", CommitWorkspaceChanges { conversation_id, subject, body, files } => |ctx, sink| ctx.commit_workspace_changes(&conversation_id, &subject, &body, &files, sink).await?;
    direct "push_workspace_branch", PushWorkspaceBranch { conversation_id, remote, branch } => |ctx, sink| ctx.push_workspace_branch(&conversation_id, remote.as_deref(), branch.as_deref(), sink).await?;
}
