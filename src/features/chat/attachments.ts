import type { Attachment } from "@/core/bindings";
import { logWarn } from "@/core/log";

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

export function readFileAsAttachment(file: File): Promise<Attachment> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      resolve({
        id: `att-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
        kind: file.type.startsWith("image/") ? "image" : "file",
        name: file.name || "pasted-file",
        mimeType: file.type || "text/plain",
        dataUrlOrPath: String(reader.result ?? ""),
        sizeBytes: file.size,
      });
    };
    reader.onerror = () => {
      const reason = reader.error?.message || "unreadable file";
      reject(new Error(`Failed to read ${file.name || "file"}: ${reason}`));
    };
    reader.readAsDataURL(file);
  });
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
