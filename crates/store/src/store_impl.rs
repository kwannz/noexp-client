use kernel::{
    AppResult, Attachment, CompactionSegment, Conversation, ConversationTreeView,
    GatewayReportedUsage, GlobalConfig, MessageNode, MessageRole, PromptCacheKey, ReportedContext,
    RunTraceEvent, Skill, SshHostConfig, Store, StoredOutput, TokenBudget, TokenUsage,
};

use crate::sqlite::SqliteStore;
use crate::tree::TreeEngine;

impl Store for SqliteStore {
    fn get_config(&self) -> AppResult<GlobalConfig> {
        SqliteStore::get_config(self)
    }

    fn get_config_without_secret(&self) -> AppResult<GlobalConfig> {
        SqliteStore::get_config_without_secret(self)
    }

    fn require_offered_model(&self, model_id: &str) -> AppResult<()> {
        SqliteStore::require_offered_model(self, model_id)
    }

    fn get_skill(&self, preset_id: &str) -> AppResult<Option<Skill>> {
        SqliteStore::get_skill(self, preset_id)
    }

    fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation> {
        SqliteStore::get_conversation(self, conversation_id)
    }

    fn update_conversation_meta(
        &self,
        conversation_id: &str,
        title: Option<&str>,
        active_model: Option<&str>,
        preset_id: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        SqliteStore::update_conversation_meta(self, conversation_id, title, active_model, preset_id)
    }

    fn update_message_content_and_usage(
        &self,
        message_id: &str,
        content: &str,
        reasoning: Option<&str>,
        token_usage: Option<&TokenUsage>,
    ) -> AppResult<MessageNode> {
        SqliteStore::update_message_content_and_usage(
            self,
            message_id,
            content,
            reasoning,
            token_usage,
        )
    }

    fn update_message_reasoning_duration(
        &self,
        message_id: &str,
        duration_ms: Option<u64>,
    ) -> AppResult<MessageNode> {
        SqliteStore::update_message_reasoning_duration(self, message_id, duration_ms)
    }

    fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode> {
        SqliteStore::get_message_node(self, message_id)
    }

    fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        SqliteStore::get_conversation_nodes(self, conversation_id)
    }

    fn delete_message_node(&self, message_id: &str) -> AppResult<bool> {
        SqliteStore::delete_message_node(self, message_id)
    }

    fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        TreeEngine::new(self.clone()).get_tree_view(conversation_id)
    }

    fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        TreeEngine::new(self.clone()).get_active_path(conversation_id)
    }

    fn list_group_bots(&self, conversation_id: &str) -> AppResult<Vec<kernel::GroupBot>> {
        self.read_group_bots(conversation_id)
    }

    fn save_group_bots(&self, conversation_id: &str, bots: &[kernel::GroupBot]) -> AppResult<()> {
        self.replace_group_bots(conversation_id, bots)
    }

    fn add_bot_reply(
        &self,
        conversation_id: &str,
        parent_id: &str,
        bot: &kernel::GroupBot,
        content: String,
    ) -> AppResult<MessageNode> {
        self.insert_bot_reply(conversation_id, parent_id, bot, content)
    }

    fn add_message_branch(
        &self,
        conversation_id: &str,
        parent_id: Option<String>,
        role: MessageRole,
        model: Option<String>,
        content: String,
        reasoning: Option<String>,
        attachments: Vec<Attachment>,
        token_usage: Option<TokenUsage>,
    ) -> AppResult<MessageNode> {
        TreeEngine::new(self.clone()).add_message_branch(
            conversation_id,
            parent_id,
            role,
            model,
            content,
            reasoning,
            attachments,
            token_usage,
        )
    }

    fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
        live_messages: &dyn Fn() -> Vec<kernel::StreamingMessageSnapshot>,
    ) -> AppResult<Conversation> {
        TreeEngine::new(self.clone()).fork_conversation(
            conversation_id,
            from_message_id,
            live_messages,
        )
    }

    fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        TreeEngine::new(self.clone()).get_token_budget(conversation_id)
    }

    fn save_stored_output_for_conversation(
        &self,
        conversation_id: Option<&str>,
        entry: &StoredOutput,
    ) -> AppResult<StoredOutput> {
        SqliteStore::save_stored_output_for_conversation(self, conversation_id, entry)
    }

    fn get_stored_output_for_conversation(
        &self,
        conversation_id: &str,
        ref_id: &str,
    ) -> AppResult<StoredOutput> {
        SqliteStore::get_stored_output_for_conversation(self, conversation_id, ref_id)
    }

    fn count_stored_outputs_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        SqliteStore::count_stored_outputs_for_conversation(self, conversation_id)
    }

    fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>> {
        SqliteStore::list_ssh_profiles(self)
    }

    fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshHostConfig> {
        SqliteStore::get_ssh_profile(self, profile_id)
    }

    fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig> {
        SqliteStore::save_ssh_profile(self, profile)
    }

    fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        SqliteStore::delete_ssh_profile(self, profile_id)
    }

    fn list_compaction_segments(&self, conversation_id: &str) -> AppResult<Vec<CompactionSegment>> {
        SqliteStore::list_compaction_segments(self, conversation_id)
    }

    fn save_compaction_segment(&self, segment: &CompactionSegment) -> AppResult<CompactionSegment> {
        SqliteStore::save_compaction_segment(self, segment)
    }

    fn context_epoch(&self, conversation_id: &str) -> AppResult<i64> {
        SqliteStore::context_epoch(self, conversation_id)
    }

    fn record_request_usage(
        &self,
        conversation_id: &str,
        run_id: &str,
        message_id: &str,
        context_epoch: i64,
        usage: &GatewayReportedUsage,
        cache_key: PromptCacheKey,
    ) -> AppResult<()> {
        SqliteStore::record_request_usage(
            self,
            conversation_id,
            run_id,
            message_id,
            context_epoch,
            usage,
            cache_key,
        )
    }

    fn reported_context(&self, conversation_id: &str) -> AppResult<Vec<ReportedContext>> {
        SqliteStore::reported_context(self, conversation_id)
    }

    fn append_run_item(
        &self,
        message_id: &str,
        run_id: &str,
        turn: u32,
        item: &kernel::RunItem,
    ) -> AppResult<()> {
        SqliteStore::append_run_item(self, message_id, run_id, turn, item)
    }

    fn run_items(&self, message_ids: &[&str]) -> AppResult<kernel::RunItemsByMessage> {
        SqliteStore::run_items(self, message_ids)
    }

    fn append_run_trace(&self, event: &RunTraceEvent) -> AppResult<()> {
        SqliteStore::append_run_trace(self, event)
    }

    fn list_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<RunTraceEvent>> {
        SqliteStore::list_run_trace(self, run_id, conversation_id, limit)
    }

    fn upsert_run_state(
        &self,
        run_id: &str,
        parent_run_id: Option<&str>,
        conversation_id: &str,
        assistant_message_id: &str,
        model_id: &str,
        phase: kernel::RunPhase,
    ) -> AppResult<()> {
        SqliteStore::upsert_run_state(
            self,
            run_id,
            parent_run_id,
            conversation_id,
            assistant_message_id,
            model_id,
            phase,
        )
    }

    fn update_run_tool_state(&self, run_id: &str, tool_name: &str, status: &str) -> AppResult<()> {
        SqliteStore::update_run_tool_state(self, run_id, tool_name, status)
    }

    fn get_palace(&self, palace_id: &str) -> AppResult<kernel::PalaceConfig> {
        SqliteStore::get_palace(self, palace_id)
    }

    fn list_conversation_palaces(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<kernel::ConversationPalaceMount>> {
        SqliteStore::list_conversation_palaces(self, conversation_id)
    }

    fn list_site_permissions(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<kernel::SitePermission>> {
        SqliteStore::list_site_permissions(self, conversation_id)
    }

    fn grant_site_permission(
        &self,
        conversation_id: &str,
        origin: &str,
    ) -> AppResult<kernel::SitePermission> {
        SqliteStore::grant_site_permission(self, conversation_id, origin)
    }

    fn list_conversation_capabilities(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<kernel::ConversationCapability>> {
        SqliteStore::list_conversation_capabilities(self, conversation_id)
    }

    fn grant_conversation_capability(
        &self,
        conversation_id: &str,
        capability: kernel::CapabilityKind,
    ) -> AppResult<kernel::ConversationCapability> {
        SqliteStore::grant_conversation_capability(self, conversation_id, capability)
    }

    fn update_conversation_browser_state(
        &self,
        conversation_id: &str,
        profile_id: Option<Option<&str>>,
        state: Option<kernel::BrowserControlState>,
        space_id: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        SqliteStore::update_conversation_browser_state(
            self,
            conversation_id,
            profile_id,
            state,
            space_id,
        )
    }

    fn list_plugins(&self) -> AppResult<Vec<kernel::PluginRecord>> {
        SqliteStore::list_plugins(self)
    }
    fn upsert_plugin(&self, record: &kernel::PluginRecord) -> AppResult<kernel::PluginRecord> {
        SqliteStore::upsert_plugin(self, record)
    }
    fn list_user_guard_rules(&self) -> AppResult<Vec<kernel::UserGuardRule>> {
        SqliteStore::list_user_guard_rules(self)
    }
    fn save_user_guard_rule(
        &self,
        rule: &kernel::UserGuardRule,
    ) -> AppResult<kernel::UserGuardRule> {
        SqliteStore::save_user_guard_rule(self, rule)
    }
    fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool> {
        SqliteStore::delete_user_guard_rule(self, rule_id)
    }
    fn list_guard_rule_exceptions(&self) -> AppResult<Vec<kernel::GuardRuleException>> {
        SqliteStore::list_guard_rule_exceptions(self)
    }
    fn save_guard_rule_exception(
        &self,
        ex: &kernel::GuardRuleException,
    ) -> AppResult<kernel::GuardRuleException> {
        SqliteStore::save_guard_rule_exception(self, ex)
    }
    fn delete_guard_rule_exception(&self, exception_id: &str) -> AppResult<bool> {
        SqliteStore::delete_guard_rule_exception(self, exception_id)
    }
    fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()> {
        SqliteStore::reset_user_guard_rules_and_exceptions(self)
    }

    fn list_custom_roles(&self) -> AppResult<Vec<kernel::CustomRoleConfig>> {
        SqliteStore::list_custom_roles(self)
    }
    fn save_custom_role(
        &self,
        role: &kernel::CustomRoleConfig,
    ) -> AppResult<kernel::CustomRoleConfig> {
        SqliteStore::save_custom_role(self, role)
    }
    fn record_telemetry_metric(
        &self,
        event: &str,
        error_code: Option<&str>,
        source_file: Option<&str>,
        source_line: Option<u32>,
        module_path: Option<&str>,
        duration_ms: u32,
        tokens: u32,
    ) -> AppResult<()> {
        SqliteStore::record_telemetry_metric(
            self,
            event,
            error_code,
            source_file,
            source_line,
            module_path,
            duration_ms,
            tokens,
        )
    }
    fn update_conversation_reasoning_effort(
        &self,
        conversation_id: &str,
        effort: kernel::ReasoningEffort,
    ) -> AppResult<kernel::Conversation> {
        SqliteStore::update_conversation_reasoning_effort(self, conversation_id, effort)
    }
    fn pending_workspace_root(&self, id: &str) -> AppResult<Option<String>> {
        self.pending_workspace_destination(id)
    }

    fn provision_workspace(
        &self,
        conversation_id: &str,
        proposed: &str,
        create: &dyn Fn(&str, kernel::WorkspaceProvisionStep) -> AppResult<()>,
    ) -> AppResult<Option<String>> {
        self.provision_workspace_root(conversation_id, proposed, create)
    }

    fn save_git_checkpoint(&self, cp: &kernel::GitCheckpoint) -> AppResult<kernel::GitCheckpoint> {
        SqliteStore::save_git_checkpoint(self, cp)
    }
    fn get_workflow_state(
        &self,
        conversation_id: &str,
    ) -> AppResult<Option<kernel::WorkflowState>> {
        SqliteStore::get_workflow_state(self, conversation_id)
    }
    fn save_workflow_state(
        &self,
        state: &kernel::WorkflowState,
    ) -> AppResult<kernel::WorkflowState> {
        SqliteStore::save_workflow_state(self, state)
    }
    fn save_workflow_evidence(&self, state: &kernel::WorkflowState) -> AppResult<()> {
        SqliteStore::save_workflow_evidence(self, state)
    }
    fn save_terminal_history(
        &self,
        conversation_id: Option<&str>,
        res: &kernel::TerminalExecResult,
    ) -> AppResult<()> {
        SqliteStore::save_terminal_history(self, conversation_id, res)
    }
    fn get_hook_approval(&self, workspace_root: &str) -> AppResult<Option<String>> {
        SqliteStore::get_hook_approval(self, workspace_root)
    }
    fn save_hook_approval(&self, workspace_root: &str, config_sha256: &str) -> AppResult<()> {
        SqliteStore::save_hook_approval(self, workspace_root, config_sha256)
    }
    fn save_fanout_session(
        &self,
        session: &kernel::FanoutSessionView,
    ) -> AppResult<kernel::FanoutSessionView> {
        SqliteStore::save_fanout_session(self, session)
    }
    fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<kernel::FanoutSessionView>> {
        SqliteStore::get_fanout_session(self, session_id, conversation_id)
    }
    fn list_message_queue(&self, conversation_id: &str) -> AppResult<kernel::MessageQueueSnapshot> {
        SqliteStore::list_message_queue(self, conversation_id)
    }
    fn enqueue_message(
        &self,
        conversation_id: &str,
        content: &str,
        attachments: &[kernel::Attachment],
    ) -> AppResult<kernel::QueuedMessage> {
        SqliteStore::enqueue_message(self, conversation_id, content, attachments)
    }
    fn claim_queued_message(
        &self,
        conversation_id: &str,
        dispatched_run_id: &str,
        message_id: Option<&str>,
    ) -> AppResult<Option<kernel::QueuedMessage>> {
        SqliteStore::claim_queued_message(self, conversation_id, dispatched_run_id, message_id)
    }
    fn confirm_run_inputs(
        &self,
        run_id: &str,
        assistant_message_id: &str,
        queued_ids: &[String],
    ) -> AppResult<bool> {
        SqliteStore::confirm_run_inputs(self, run_id, assistant_message_id, queued_ids)
    }
    fn set_message_queue_paused(
        &self,
        conversation_id: &str,
        paused: bool,
        reason: Option<&str>,
    ) -> AppResult<kernel::MessageQueueSnapshot> {
        SqliteStore::set_message_queue_paused(self, conversation_id, paused, reason)
    }
    fn complete_dispatched_queued_message(&self, run_id: &str) -> AppResult<Option<String>> {
        SqliteStore::complete_dispatched_queued_message(self, run_id)
    }
    fn recover_orphaned_dispatched_messages(&self) -> AppResult<Vec<kernel::QueuedMessage>> {
        SqliteStore::recover_orphaned_dispatched_messages(self)
    }
    fn has_conversation_file_edit_grant(&self, conversation_id: &str) -> AppResult<bool> {
        SqliteStore::has_conversation_file_edit_grant(self, conversation_id)
    }
    fn grant_conversation_file_edit(&self, conversation_id: &str) -> AppResult<()> {
        SqliteStore::grant_conversation_file_edit(self, conversation_id)
    }
    fn get_skill_approval(
        &self,
        workspace_root: &str,
        skill_name: &str,
    ) -> AppResult<Option<String>> {
        SqliteStore::get_skill_approval(self, workspace_root, skill_name)
    }
    fn save_skill_approval(
        &self,
        workspace_root: &str,
        skill_name: &str,
        skill_sha256: &str,
    ) -> AppResult<()> {
        SqliteStore::save_skill_approval(self, workspace_root, skill_name, skill_sha256)
    }
}
