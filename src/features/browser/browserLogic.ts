import type {
  BrowserProfileInfo,
  BrowserSpaceStatus,
  SitePermission,
} from "@/core/bindings";

export interface BrowserActionControlState {
  mode: "run" | "stop";
  disabled: boolean;
}

export function extractErrorMessage(err: unknown): string {
  if (err instanceof Error) {
    return err.message;
  }
  if (typeof err === "string") {
    return err;
  }
  if (err && typeof err === "object" && "message" in err) {
    const msg = (err as { message?: unknown }).message;
    if (typeof msg === "string") return msg;
  }
  return String(err);
}

/**
 * Returns true when an error indicates that `ego-browser` is not installed or its daemon is unreachable.
 */
export function isEgoUnavailableError(err: unknown): boolean {
  const text = extractErrorMessage(err).toLowerCase();
  return (
    text.includes("ego-browser binary not found") ||
    text.includes("configured ego-browser binary does not exist") ||
    text.includes("failed to spawn ego-browser") ||
    text.includes("daemon unavailable") ||
    text.includes("enoent")
  );
}

/**
 * Computes whether the primary browser toolbar action should show "Run" or an active "Stop" control [U-16].
 * Both local manual runs (`runningBrowser`) and agent-driven busy spaces (`spaceStatus === "busy"`)
 * expose an enabled Stop button so users can cancel in-flight actions immediately.
 */
export function resolveBrowserActionControl(params: {
  hasActiveSpace: boolean;
  runningBrowser: boolean;
  cancelling: boolean;
  spaceStatus?: BrowserSpaceStatus | null;
  hasUrl: boolean;
}): BrowserActionControlState {
  const inFlight =
    params.hasActiveSpace &&
    (params.runningBrowser || params.spaceStatus === "busy");
  if (inFlight) {
    return {
      mode: "stop",
      disabled: params.cancelling,
    };
  }
  return {
    mode: "run",
    disabled: !params.hasActiveSpace || !params.hasUrl,
  };
}

export function formatProfileOptionLabel(
  profile: BrowserProfileInfo,
  formatDefault: (name: string) => string,
): string {
  const cleanName = profile.name.trim() || profile.id;
  return profile.isDefault ? formatDefault(cleanName) : cleanName;
}

export function pickDefaultProfileId(
  profiles: readonly BrowserProfileInfo[],
  currentId: string,
): string {
  if (currentId && profiles.some((p) => p.id === currentId)) {
    return currentId;
  }
  const defaultProfile = profiles.find((p) => p.isDefault);
  return defaultProfile?.id ?? profiles[0]?.id ?? "";
}

export async function cancelActiveBrowserSpace(
  spaceId: string,
  cancelFn: (id: string) => Promise<boolean>,
): Promise<boolean> {
  const trimmed = spaceId.trim();
  if (!trimmed) return false;
  return cancelFn(trimmed);
}

export function removeRevokedOrigin(
  permissions: readonly SitePermission[],
  origin: string,
): SitePermission[] {
  return permissions.filter((entry) => entry.origin !== origin);
}
