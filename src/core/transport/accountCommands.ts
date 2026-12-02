import type { AccountStatus, AccountSummary, SignInStarted, SignOutResult } from "@/core/bindings";
import type { CommandArgs as Args, CommandInvoker } from "@/core/transport/types";

export function createAccountTransport(callCommand: CommandInvoker) {
  return {
    noexpAccountStatus(): Promise<AccountStatus> {
      return callCommand({ cmd: "noexp_account_status" });
    },
    noexpSignInStart(args: Args<"noexp_sign_in_start">): Promise<SignInStarted> {
      return callCommand({ cmd: "noexp_sign_in_start", args });
    },
    noexpSignInCancel(loginId: string): Promise<null> {
      return callCommand({ cmd: "noexp_sign_in_cancel", args: { loginId } });
    },
    noexpSignInOpen(loginId: string): Promise<null> {
      return callCommand({ cmd: "noexp_sign_in_open", args: { loginId } });
    },
    noexpAccountRefresh(): Promise<AccountSummary> {
      return callCommand({ cmd: "noexp_account_refresh" });
    },
    noexpAccountSetup(deviceName: string): Promise<null> {
      return callCommand({ cmd: "noexp_account_setup", args: { deviceName } });
    },
    noexpSignOut(clearAppKey: boolean): Promise<SignOutResult> {
      return callCommand({ cmd: "noexp_sign_out", args: { clearAppKey } });
    },
    openNoexpPage(page: Args<"open_noexp_page">["page"]): Promise<null> {
      return callCommand({ cmd: "open_noexp_page", args: { page } });
    },
  };
}
