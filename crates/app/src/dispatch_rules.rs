//! User Guard Rules and Custom Agent Roles command handlers (`crates/app/src/dispatch_rules.rs`).

use core::guard::user_rules::GuardRulesSnapshot;
use core::guard::user_rules::{
    build_guard_rules_snapshot, delete_rule_exception_with_audit, delete_user_rule_with_audit,
    reset_guard_rules_with_audit, validate_and_save_rule_exception, validate_and_save_user_rule,
};
use core::run::role_resolution::AgentRoleInfo;
use core::run::role_resolution::{list_all_agent_roles, validate_and_save_custom_role};
use core::tools::delegate::BuiltInRole;
use kernel::{AppError, AppResult, CustomRoleConfig, GuardRuleException, UserGuardRule};

use crate::wiring::AppContext;

impl AppContext {
    pub fn list_guard_rules(&self) -> AppResult<GuardRulesSnapshot> {
        build_guard_rules_snapshot(self.store.as_ref())
    }

    pub fn save_user_guard_rule(&self, rule: UserGuardRule) -> AppResult<UserGuardRule> {
        validate_and_save_user_rule(self.store.as_ref(), &rule)
    }

    pub fn delete_user_guard_rule(&self, rule_id: &str) -> AppResult<bool> {
        delete_user_rule_with_audit(self.store.as_ref(), rule_id)
    }

    pub fn save_rule_exception(&self, ex: GuardRuleException) -> AppResult<GuardRuleException> {
        validate_and_save_rule_exception(self.store.as_ref(), &ex)
    }

    pub fn delete_rule_exception(&self, exception_id: &str) -> AppResult<bool> {
        delete_rule_exception_with_audit(self.store.as_ref(), exception_id)
    }

    pub fn reset_guard_rules(&self) -> AppResult<GuardRulesSnapshot> {
        reset_guard_rules_with_audit(self.store.as_ref())
    }

    pub fn list_agent_roles(&self) -> AppResult<Vec<AgentRoleInfo>> {
        list_all_agent_roles(self.store.as_ref())
    }

    pub fn save_custom_role(&self, role: CustomRoleConfig) -> AppResult<CustomRoleConfig> {
        validate_and_save_custom_role(self.store.as_ref(), &role)
    }

    pub fn delete_custom_role(&self, role_id: &str) -> AppResult<bool> {
        if BuiltInRole::from_str_name(role_id).is_some() {
            return Err(AppError::InvalidInput(format!(
                "Built-in role '{role_id}' cannot be deleted"
            )));
        }
        self.store.delete_custom_role(role_id)
    }
}
