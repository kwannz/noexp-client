import type { AccountStatus } from "@/core/bindings";
import type { CommandArgs as Args, CommandInvoker } from "@/core/transport/types";

export function createAccountTransport(callCommand: CommandInvoker) {
  return {
    /** EXT-OPEN-01: this build's gateway pages and the suggested device name; no network request. */
    noexpAccountStatus(): Promise<AccountStatus> {
      return callCommand({ cmd: "noexp_account_status" });
    },
    /** EXT-OPEN-01: opens a gateway page through the system launcher (desktop shell only). */
    openNoexpPage(page: Args<"open_noexp_page">["page"]): Promise<null> {
      return callCommand({ cmd: "open_noexp_page", args: { page } });
    },
  };
}
