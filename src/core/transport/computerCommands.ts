import type {
  ComputerActionResult,
  ComputerScreenshotResult,
  ComputerSnapshotResult,
  ComputerStatus,
  ComputerWindowInfo,
} from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
} from "@/core/transport/types";

export function createComputerTransport(callCommand: CommandInvoker) {
  return {
    async getComputerStatus(): Promise<ComputerStatus> {
      return callCommand<ComputerStatus>({ cmd: "get_computer_status" });
    },

    async listComputerWindows(
      app?: Args<"list_computer_windows">["app"],
    ): Promise<ComputerWindowInfo[]> {
      return callCommand<ComputerWindowInfo[]>({
        cmd: "list_computer_windows",
        args: { app: app ?? null },
      });
    },

    async snapshotComputer(
      req: Args<"snapshot_computer">["req"],
    ): Promise<ComputerSnapshotResult> {
      return callCommand<ComputerSnapshotResult>({
        cmd: "snapshot_computer",
        args: { req },
      });
    },

    async executeComputerAction(
      req: Args<"execute_computer_action">["req"],
      conversationId?: Args<"execute_computer_action">["conversationId"],
    ): Promise<ComputerActionResult> {
      return callCommand<ComputerActionResult>({
        cmd: "execute_computer_action",
        args: { conversationId: conversationId ?? null, req },
      });
    },

    /** Global stop: cancels desktop-control runs, approval waits and in-flight actions. */
    async stopComputerControl(): Promise<number> {
      return callCommand<number>({ cmd: "stop_computer_control" });
    },

    async captureComputerScreenshot(
      req: Args<"capture_computer_screenshot">["req"],
    ): Promise<ComputerScreenshotResult> {
      return callCommand<ComputerScreenshotResult>({
        cmd: "capture_computer_screenshot",
        args: { req },
      });
    },
  };
}
