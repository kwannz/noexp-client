import type {
  ComputerActionRequest,
  ComputerActionResult,
  ComputerScreenshotRequest,
  ComputerScreenshotResult,
  ComputerSnapshotRequest,
  ComputerSnapshotResult,
  ComputerStatus,
  ComputerWindowInfo,
} from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/goalCommands";

export function createComputerTransport(callCommand: CommandInvoker) {
  return {
    async getComputerStatus(): Promise<ComputerStatus> {
      return callCommand<ComputerStatus>({ cmd: "get_computer_status" });
    },

    async listComputerWindows(app?: string | null): Promise<ComputerWindowInfo[]> {
      return callCommand<ComputerWindowInfo[]>({
        cmd: "list_computer_windows",
        args: { app: app ?? null },
      });
    },

    async snapshotComputer(
      req: ComputerSnapshotRequest,
    ): Promise<ComputerSnapshotResult> {
      return callCommand<ComputerSnapshotResult>({
        cmd: "snapshot_computer",
        args: { req },
      });
    },

    async executeComputerAction(
      req: ComputerActionRequest,
      conversationId?: string | null,
    ): Promise<ComputerActionResult> {
      return callCommand<ComputerActionResult>({
        cmd: "execute_computer_action",
        args: { conversationId: conversationId ?? null, req },
      });
    },

    async captureComputerScreenshot(
      req: ComputerScreenshotRequest,
    ): Promise<ComputerScreenshotResult> {
      return callCommand<ComputerScreenshotResult>({
        cmd: "capture_computer_screenshot",
        args: { req },
      });
    },
  };
}
