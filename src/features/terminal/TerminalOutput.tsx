import type { ReactNode } from "react";
import { useI18n } from "@/core/i18n";
import { loopbackPreviewUrl } from "@/core/loopbackPreview";

interface TerminalOutputProps {
  text: string;
  entryOwner: string | null;
  activeOwner: string | null;
  onOpen?: (owner: string, url: string) => void;
}

const ADDRESS = /\bhttps?:\/\/[^\s\x00-\x1f\x7f<>"'`]+/gi;

// Trailing prose punctuation is not part of the address; a closing parenthesis is kept only
// when the address itself opened one, so wiki-style paths survive.
function trimAddress(raw: string): string {
  let address = raw.replace(/[.,;:!?]+$/, "");
  if (address.endsWith(")")) {
    const excess = address.split(")").length - address.split("(").length;
    const closing = /\)+$/.exec(address)?.[0].length ?? 0;
    if (excess > 0) address = address.slice(0, -Math.min(excess, closing));
  }
  return address;
}

function openableAddress(address: string): boolean {
  if (address.includes("\\")) return false;
  try {
    const parsed = new URL(address);
    return (parsed.protocol === "http:" || parsed.protocol === "https:") && !parsed.username && !parsed.password;
  } catch {
    return false;
  }
}

// The transcript stays selectable text. Only a deliberate click on an address of the task that is
// in front hands it to the workbench, and its label says whether it opens in the preview or ego lite.
export function TerminalOutput({ text, entryOwner, activeOwner, onOpen }: TerminalOutputProps) {
  const { t } = useI18n();
  if (!entryOwner || entryOwner !== activeOwner || !onOpen) return <>{text}</>;

  const parts: ReactNode[] = [];
  let offset = 0;
  for (const match of text.matchAll(ADDRESS)) {
    const start = match.index;
    const address = trimAddress(match[0]);
    if (!openableAddress(address)) continue;
    const label = t(loopbackPreviewUrl(address) ? "terminal.openAddressInPreview" : "terminal.openAddress");
    parts.push(
      text.slice(offset, start),
      <button
        key={start}
        type="button"
        title={label}
        aria-label={`${label} · ${address}`}
        className="inline cursor-pointer select-text break-all bg-transparent p-0 text-current underline decoration-dotted underline-offset-2 hover:text-accent-cool"
        onClick={(event) => {
          const selection = window.getSelection();
          if (selection && !selection.isCollapsed && event.currentTarget.contains(selection.anchorNode)) return;
          onOpen(entryOwner, address);
        }}
      >
        {address}
      </button>,
    );
    offset = start + address.length;
  }
  return <>{parts}{text.slice(offset)}</>;
}
