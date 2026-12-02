/**
 * CREAO-07: copies UTF-8 text files from this device into a folder of the conversation's bound
 * workspace. Each file is written through the Files tool's own save command with no expected
 * revision, which creates the file only if its name is still free (WKS-032 otherwise), under the
 * same write lock, permission mode and protected-path rules as every other editor save.
 */
import type { TranslateFn } from "@/core/i18n";
import { describeAppError } from "@/core/errors";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

/** The workspace's largest saved file (the server's MAX_WORKSPACE_READ_BYTES); larger ones are not read. */
const MAX_COPY_BYTES = 5 * 1024 * 1024;

export interface CopyFailure {
  name: string;
  message: string;
}

/** The text of a device file, or null when it is not UTF-8 text the workspace can save. */
async function deviceText(file: File): Promise<string | null> {
  if (file.size > MAX_COPY_BYTES) return null;
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (bytes.includes(0)) return null;
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return null;
  }
}

/** Copies `files` one by one into `directory` (relative to the bound folder; "" is its top). */
export async function copyLocalTextFiles(
  conversationId: string,
  directory: string,
  files: readonly File[],
  t: TranslateFn,
): Promise<{ copied: string[]; failed: CopyFailure[] }> {
  const copied: string[] = [];
  const failed: CopyFailure[] = [];
  for (const file of files) {
    const relPath = directory ? `${directory}/${file.name}` : file.name;
    try {
      const text = await deviceText(file);
      if (text === null) {
        logWarn("files", `copy_refused_not_text "${relPath}"`, file.size);
        failed.push({ name: file.name, message: t("files.copyNotText", { name: file.name }) });
        continue;
      }
      await ipc.writeWorkspaceFile(conversationId, relPath, text, null);
      copied.push(relPath);
    } catch (reason) {
      logWarn("files", `copy_failed "${relPath}"`, reason);
      // The summary only: an editor's next step (reload the draft) does not apply to a copy.
      failed.push({ name: file.name, message: t("files.copyFailed", { name: file.name, reason: describeAppError(reason, t).summary }) });
    }
  }
  return { copied, failed };
}
