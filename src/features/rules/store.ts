/**
 * 职责：三层安全护栏规则快照状态库（`snapshot`）。
 * 边界与依赖：基于 `@/core/createResourceStore` 构建，通过 `@/core/transport` 调用后端安全护栏命令。
 * 核心不变量/约束：并发读取经代际守卫防乱序覆写；任何变更后自动同步最新 `GuardRulesSnapshot`。
 */
import type { GuardRuleException, GuardRulesSnapshot, UserGuardRule } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
import { ipc } from "@/core/transport";

interface RulesFields {
  snapshot: GuardRulesSnapshot | null;
  load: () => Promise<void>;
  saveUserRule: (rule: UserGuardRule) => Promise<boolean>;
  deleteUserRule: (ruleId: string) => Promise<boolean>;
  saveException: (ex: GuardRuleException) => Promise<boolean>;
  deleteException: (exceptionId: string) => Promise<boolean>;
  resetAll: () => Promise<boolean>;
}

export const useRulesStore = createResourceStore<RulesFields>(({ runLoad, runSave }) => {
  const mutateAndReload = (op: () => Promise<unknown>) =>
    runSave(async () => {
      await op();
      return { result: true, patch: { snapshot: await ipc.listGuardRules() } };
    }, false);

  return {
    snapshot: null,
    load: () => runLoad(async () => ({ snapshot: await ipc.listGuardRules() })),
    saveUserRule: (rule) => mutateAndReload(() => ipc.saveUserGuardRule(rule)),
    deleteUserRule: (ruleId) => mutateAndReload(() => ipc.deleteUserGuardRule(ruleId)),
    saveException: (ex) => mutateAndReload(() => ipc.saveRuleException(ex)),
    deleteException: (exceptionId) => mutateAndReload(() => ipc.deleteRuleException(exceptionId)),
    resetAll: () =>
      runSave(async () => ({ result: true, patch: { snapshot: await ipc.resetGuardRules() } }), false),
  };
});
