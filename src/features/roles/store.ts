/**
 * 职责：内置与自定义智能体角色定义状态库（`roles`）。
 * 边界与依赖：基于 `@/core/createResourceStore` 构建，通过 `@/core/transport` 读写后端角色列表。
 * 核心不变量/约束：并发刷新走单调代际防乱序覆写；不持有抽屉开关状态。
 */
import type { AgentRoleInfo, CustomRoleConfig } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
import { ipc } from "@/core/transport";

interface RolesFields {
  roles: AgentRoleInfo[];
  load: () => Promise<void>;
  saveCustomRole: (role: CustomRoleConfig) => Promise<boolean>;
  deleteCustomRole: (roleId: string) => Promise<boolean>;
}

export const useRolesStore = createResourceStore<RolesFields>(({ runLoad, runSave }) => ({
  roles: [],
  load: () => runLoad(async () => ({ roles: await ipc.listAgentRoles() })),
  saveCustomRole: (role) =>
    runSave(async () => {
      await ipc.saveCustomRole(role);
      return { result: true, patch: { roles: await ipc.listAgentRoles() } };
    }, false),
  deleteCustomRole: (roleId) =>
    runSave(async () => {
      await ipc.deleteCustomRole(roleId);
      return { result: true, patch: { roles: await ipc.listAgentRoles() } };
    }, false),
}));
