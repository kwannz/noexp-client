import type { Command, CommandResultMap } from "@/core/bindings";

/** Every command name in the generated `Command` binding. */
type CommandName = Command["cmd"];

/** The envelope of command `C`, as the generated `Command` binding declares it. */
export type CommandOf<C extends CommandName> = { [P in C]: Extract<Command, { cmd: P }> }[C];

/**
 * What command `C` answers with (FE-STATE-07), from the map the binding export derives from
 * each handler's Rust return type. `unknown` marks the commands whose Rust result is an
 * untyped JSON value; their callers check the value before reading it.
 */
export type CommandResult<C extends CommandName> = CommandResultMap[C];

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
 * discriminated union, so `cmd` and its `args` keys must match it, and the
 * answer is typed by `CommandResult` for that `cmd`. A failure rejects with a
 * `CommandError` on both shells.
 */
export type CommandInvoker = <C extends CommandName>(
  command: CommandOf<C>,
  options?: CommandOptions,
) => Promise<CommandResult<C>>;
