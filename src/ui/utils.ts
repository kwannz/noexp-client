import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export {
  formatContextWindow,
  formatMultiplier,
  formatTokens,
  formatUsd,
} from "@/ui/format";
export { copyToClipboard } from "@/ui/clipboard";
export { formatShortcut, isMacPlatform } from "@/ui/platform";
export { extractErrorMessage } from "@/core/errors";

export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}

export function estimateTokens(text: string): number {
  if (!text || typeof text !== "string") return 0;
  let cjk = 0;
  let other = 0;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (
      (code >= 0x4e00 && code <= 0x9fff) ||
      (code >= 0x3400 && code <= 0x4dbf) ||
      (code >= 0x3040 && code <= 0x30ff) ||
      (code >= 0xac00 && code <= 0xd7af)
    ) {
      cjk++;
    } else {
      other++;
    }
  }
  return Math.max(1, Math.ceil(cjk * 1.45 + other / 4));
}
