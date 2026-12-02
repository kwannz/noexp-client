import type { Command } from "@/core/bindings";

/** Every command name in the generated `Command` binding. */
type CommandName = Command["cmd"];

/** The argument object the generated binding declares for command `C`. */
export type CommandArgs<C extends CommandName> =
  Extract<Command, { cmd: C }> extends { args: infer A } ? A : never;

/**
 * `CommandArgs<C>` with the fields in `K` made optional for callers; the
 * wrapper fills those fields before dispatching the command.
 */
export type CommandParams<
  C extends CommandName,
  K extends keyof CommandArgs<C>,
> = Omit<CommandArgs<C>, K> & Partial<Pick<CommandArgs<C>, K>>;

/** How one command is delivered. */
export interface CommandOptions {
  /**
   * Lets the HTTP request finish after the page unloads (fetch `keepalive`), for the
   * last save a closing or reloading page sends. The desktop shell ignores it.
   */
  keepalive?: boolean;
}

/**
 * Dispatches one command. `command` is checked against the binding's
 * discriminated union, so `cmd` and its `args` keys must match it.
 */
export type CommandInvoker = <T>(command: Command, options?: CommandOptions) => Promise<T>;
