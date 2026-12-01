/**
 * Single Source of Truth (M12 #6):
 * Sole owner of the three-layer safety rules snapshot (`snapshot`).
 */
import { create } from "zustand";
import type {
  GuardRuleException,
  GuardRulesSnapshot,
  UserGuardRule,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

interface RulesState {
  snapshot: GuardRulesSnapshot | null;
  loading: boolean;
  error: string | null;
  load: () => Promise<void>;
  saveUserRule: (rule: UserGuardRule) => Promise<boolean>;
  deleteUserRule: (ruleId: string) => Promise<boolean>;
  saveException: (ex: GuardRuleException) => Promise<boolean>;
  deleteException: (exceptionId: string) => Promise<boolean>;
  resetAll: () => Promise<boolean>;
}

export const useRulesStore = create<RulesState>((set) => ({
  snapshot: null,
  loading: false,
  error: null,

  load: async () => {
    set({ loading: true, error: null });
    try {
      const snapshot = await ipc.listGuardRules();
      set({ snapshot, loading: false });
    } catch (err) {
      set({ error: extractErrorMessage(err), loading: false });
    }
  },

  saveUserRule: async (rule) => {
    set({ error: null });
    try {
      await ipc.saveUserGuardRule(rule);
      const snapshot = await ipc.listGuardRules();
      set({ snapshot });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },

  deleteUserRule: async (ruleId) => {
    set({ error: null });
    try {
      await ipc.deleteUserGuardRule(ruleId);
      const snapshot = await ipc.listGuardRules();
      set({ snapshot });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },

  saveException: async (ex) => {
    set({ error: null });
    try {
      await ipc.saveRuleException(ex);
      const snapshot = await ipc.listGuardRules();
      set({ snapshot });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },

  deleteException: async (exceptionId) => {
    set({ error: null });
    try {
      await ipc.deleteRuleException(exceptionId);
      const snapshot = await ipc.listGuardRules();
      set({ snapshot });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },

  resetAll: async () => {
    set({ error: null });
    try {
      const snapshot = await ipc.resetGuardRules();
      set({ snapshot });
      return true;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return false;
    }
  },
}));
