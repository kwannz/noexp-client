/**
 * 职责：基于 `src/core/bindings.ts` 生成契约导出前端 RPC 命令信封、参数映射与返回值推导类型。
 * 边界与依赖：仅依赖 `@/core/bindings` 纯类型，供 `src/core/transport/*` 与上层业务调用。
 * 核心不变量/约束：所有命令名、参数键与返回类型 100% 源自后端 `Command` / `CommandArgsMap` / `CommandResultMap`，禁止手写漂移类型。
 */
import type { Command, CommandArgsMap, CommandResultMap } from "@/core/bindings";

export type CommandName = Command["cmd"];
export type CommandOf<C extends CommandName> = { [P in C]: Extract<Command, { cmd: P }> }[C];
export type CommandResult<C extends CommandName> = CommandResultMap[C];
export type CommandArgs<C extends CommandName> = CommandArgsMap[C];
export type CommandParams<
  C extends CommandName,
  K extends keyof CommandArgs<C>,
> = Omit<CommandArgs<C>, K> & Partial<Pick<CommandArgs<C>, K>>;

export interface CommandOptions {
  keepalive?: boolean;
}

export type CommandInvoker = <C extends CommandName>(
  command: CommandOf<C>,
  options?: CommandOptions,
) => Promise<CommandResult<C>>;
