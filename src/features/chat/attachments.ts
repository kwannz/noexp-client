import type { Attachment, WorkspaceFileContent } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import type { TranslateFn } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

export const MAX_ATTACHMENT_BYTES = 10 * 1024 * 1024; // 10 MB per file
export const MAX_TOTAL_ATTACHMENT_BYTES = 25 * 1024 * 1024; // 25 MB per message
export const MAX_ATTACHMENT_COUNT = 10;

export interface FileLike {
  name: string;
  type: string;
  size: number;
}

function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** CREAO-02: the most bytes of one text file whose contents go to the model (the server's limit). */
export const MAX_TEXT_ATTACHMENT_BYTES = 32 * 1024;

function attachmentId(): string {
  return `att-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
}

function dataUrl(bytes: Uint8Array, mimeType: string): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return `data:${mimeType};base64,${btoa(binary)}`;
}

/** UTF-8 text with no control characters but tab and line breaks: what the server accepts. */
function isAttachableText(bytes: Uint8Array): boolean {
  if (bytes.length > MAX_TEXT_ATTACHMENT_BYTES) return false;
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return false;
  }
  return !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/.test(text);
}

/** A file attachment whose text the model reads with the message, or a translated refusal. */
function textAttachment(name: string, mimeType: string, bytes: Uint8Array, t: TranslateFn): Attachment {
  if (!isAttachableText(bytes)) throw new Error(t("composer.files.notText", { name }));
  const type = mimeType || "text/plain";
  return { id: attachmentId(), kind: "file", name, mimeType: type, dataUrlOrPath: dataUrl(bytes, type), sizeBytes: bytes.length };
}

/** A file from this device: an image, or a UTF-8 text file of at most 32 KiB. */
export async function readFileAsAttachment(file: File, t: TranslateFn): Promise<Attachment> {
  const name = file.name || "pasted-file";
  let bytes: Uint8Array;
  try {
    bytes = new Uint8Array(await file.arrayBuffer());
  } catch (err) {
    logWarn("attachments", `read_failed "${name}"`, err);
    throw new Error(t("composer.files.readFailed", { name, reason: describeAppError(err, t).summary }));
  }
  if (file.type.startsWith("image/")) {
    return { id: attachmentId(), kind: "image", name, mimeType: file.type, dataUrlOrPath: dataUrl(bytes, file.type), sizeBytes: bytes.length };
  }
  return textAttachment(name, file.type, bytes, t);
}

/** CREAO-02: a file read from the conversation's bound folder, named by its path in that folder. */
export function workspaceFileAttachment(file: WorkspaceFileContent, t: TranslateFn): Attachment {
  if (file.isBinary || file.truncated) throw new Error(t("composer.files.notText", { name: file.relPath }));
  return textAttachment(file.relPath, "text/plain", new TextEncoder().encode(file.content), t);
}

/**
 * Reads a file of the conversation's bound folder now and turns it into an attachment: the + menu's
 * workspace picker and the Files tool (CREAO-07) both attach through it, so both send what is on disk.
 */
export async function readWorkspaceAttachment(conversationId: string, relPath: string, t: TranslateFn): Promise<Attachment> {
  let file: WorkspaceFileContent;
  try {
    file = await ipc.readWorkspaceFile(conversationId, relPath);
  } catch (err) {
    logWarn("attachments", `workspace_read_failed "${relPath}"`, err);
    throw new Error(t("composer.files.readFailed", { name: relPath, reason: describeAppError(err, t).summary }));
  }
  return workspaceFileAttachment(file, t);
}

/**
 * Validates file count, per-file size, and total attachment size before reading,
 * then reads valid files independently via Promise.allSettled so one broken file
 * never silently drops valid sibling attachments or causes an unhandled rejection (D-13).
 */
export async function processAttachmentFiles<T extends FileLike>(
  incomingFiles: ReadonlyArray<T>,
  existingAttachments: ReadonlyArray<Pick<Attachment, "sizeBytes">>,
  readerImpl: (file: T) => Promise<Attachment>,
): Promise<{ accepted: Attachment[]; errors: string[] }> {
  const errors: string[] = [];
  const toRead: T[] = [];

  let currentCount = existingAttachments.length;
  let currentTotalBytes = existingAttachments.reduce(
    (sum, att) => sum + (Number.isFinite(att.sizeBytes) ? att.sizeBytes : 0),
    0,
  );

  for (const file of incomingFiles) {
    const displayName = file.name || "pasted-file";
    if (currentCount >= MAX_ATTACHMENT_COUNT) {
      errors.push(
        `Cannot attach "${displayName}": limit is ${MAX_ATTACHMENT_COUNT} files per message.`,
      );
      continue;
    }
    if (file.size > MAX_ATTACHMENT_BYTES) {
      errors.push(
        `"${displayName}" (${formatMb(file.size)}) exceeds the ${formatMb(MAX_ATTACHMENT_BYTES)} per-file limit.`,
      );
      continue;
    }
    if (currentTotalBytes + file.size > MAX_TOTAL_ATTACHMENT_BYTES) {
      errors.push(
        `"${displayName}" exceeds the ${formatMb(MAX_TOTAL_ATTACHMENT_BYTES)} total attachment limit.`,
      );
      continue;
    }
    currentCount += 1;
    currentTotalBytes += file.size;
    toRead.push(file);
  }

  const settled = await Promise.allSettled(toRead.map((file) => readerImpl(file)));
  const accepted: Attachment[] = [];

  for (let i = 0; i < settled.length; i++) {
    const result = settled[i];
    if (result.status === "fulfilled") {
      accepted.push(result.value);
    } else {
      const displayName = toRead[i].name || "pasted-file";
      const reason =
        result.reason instanceof Error
          ? result.reason.message
          : String(result.reason ?? "Failed to read file");
      logWarn("attachments", `read_failed "${displayName}"`, result.reason);
      errors.push(
        reason.includes(displayName)
          ? reason
          : `Failed to read "${displayName}": ${reason}`,
      );
    }
  }

  return { accepted, errors };
}
