/**
 * Single Source of Truth (M12 #6):
 * Sole owner of built-in and custom agent role definitions (`roles`).
 */
import { create } from "zustand";
import type { AgentRoleInfo, CustomRoleConfig } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

interface RolesState {
  roles: AgentRoleInfo[];
  loading: boolean;
  error: string | null;
  load: () => Promise<void>;
  saveCustomRole: (role: CustomRoleConfig) => Promise<boolean>;
  deleteCustomRole: (roleId: string) => Promise<boolean>;
}

export const useRolesStore = create<RolesState>((set) => ({
  roles: [],
  loading: false,
  error: null,

  load: async () => {
    set({ loading: true, error: null });
    try {
      const roles = await ipc.listAgentRoles();
      set({ roles, loading: false });
    } catch (err) {
      set({ error: extractErrorMessage(err), loading: false });
    }
  },

  saveCustomRole: async (role) => {
    set({ error: null });
    try {
      await ipc.saveCustomRole(role);
      const roles = await ipc.listAgentRoles();
      set({ roles });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },

  deleteCustomRole: async (roleId) => {
    set({ error: null });
    try {
      await ipc.deleteCustomRole(roleId);
      const roles = await ipc.listAgentRoles();
      set({ roles });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },
}));
