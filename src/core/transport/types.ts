import type { Command } from "@/core/bindings";

export type CommandInvoker = <T>(
  command: Command,
  tauriArgs?: Record<string, unknown>,
) => Promise<T>;
