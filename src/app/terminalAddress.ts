import type { BrowserAction, BrowserExecResult, BrowserSpaceState } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { logWarn } from "@/core/log";
import { loopbackPreviewUrl } from "@/core/loopbackPreview";
import { buildManualBrowserActions } from "@/features/browser/BrowserPane";

/** The owning task's browser, as the workbench composes it (ADR-006). */
export interface TerminalAddressBrowser {
  activeOwner: () => string | null;
  /** The owning task's spaces only. */
  spaces: BrowserSpaceState[];
  activeSpaceId: string | null;
  /** Shows a local web server in the owning task's preview pane. */
  openPreview: (url: string) => void;
  showBrowser: () => void;
  allocateSpace: () => Promise<BrowserSpaceState | null>;
  selectSpace: (spaceId: string) => void;
  runActions: (spaceId: string, actions: BrowserAction[], taskDoneCleanup: boolean) => Promise<BrowserExecResult>;
  notify: (message: string, kind: "info" | "error", err?: unknown) => void;
  busyMessage: string;
}

export type TerminalAddressOutcome = "ignored" | "previewed" | "busy" | "opened" | "failed";

/**
 * Opens an address printed in a task's terminal. A local web server (see `loopbackPreviewUrl`) opens
 * in that task's preview pane, because the browser guard refuses loopback destinations by design.
 * Any other address opens in the task's own browser space, through the same navigation the address
 * bar uses, so the backend site guard is the only judge of what may load.
 * `inFlight` holds owners with an open request; a second click while one runs is ignored.
 */
export async function openTerminalAddress(
  inFlight: Set<string>,
  owner: string,
  url: string,
  browser: TerminalAddressBrowser,
): Promise<TerminalAddressOutcome> {
  if (owner !== browser.activeOwner() || inFlight.has(owner)) return "ignored";
  const preview = loopbackPreviewUrl(url);
  if (preview) {
    browser.openPreview(preview);
    return "previewed";
  }
  const actions = buildManualBrowserActions(url, "");
  if (!actions) return "ignored";
  inFlight.add(owner);
  browser.showBrowser();
  try {
    const idle = browser.spaces.filter((space) => space.status === "idle");
    if (!idle.length && browser.spaces.some((space) => space.status !== "closed")) {
      browser.notify(browser.busyMessage, "info");
      return "busy";
    }
    const space = idle.find((candidate) => candidate.spaceId === browser.activeSpaceId)
      ?? idle[0] ?? await browser.allocateSpace();
    if (!space) return "failed";
    if (space.conversationId !== owner || browser.activeOwner() !== owner) return "ignored";
    browser.selectSpace(space.spaceId);
    await browser.runActions(space.spaceId, actions, false);
    return "opened";
  } catch (err) {
    logWarn("terminal", "open_address_failed", err);
    if (browser.activeOwner() === owner) browser.notify(extractErrorMessage(err), "error", err);
    return "failed";
  } finally {
    inFlight.delete(owner);
  }
}
