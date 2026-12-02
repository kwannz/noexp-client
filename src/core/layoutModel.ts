import { parseAppError } from "@/core/errors";
import { logWarn } from "@/core/log";

export type SplitPaneTab = "files" | "browser" | "preview" | "terminal" | "review" | "diff" | "desktop";

export function isCenterApprovalCovered(
  anyOverlayOpen: boolean,
  isCompactViewport: boolean,
  splitOpen: boolean,
  sidebarOpen: boolean,
): boolean {
  return anyOverlayOpen || (isCompactViewport && (splitOpen || sidebarOpen));
}

export function shouldAutoCollapsePeerPane(viewportWidth: number): boolean {
  return viewportWidth < 1240;
}

/**
 * Canonical M17 Panel Swap & Layout Persistence Model (`src/core/layoutModel.ts`).
 *
 * Persisted in `localStorage` keyed by viewport width tier:
 *   - `wide`:   >= 1440px (`noexp-layout-v1-wide`)
 *   - `medium`: 1024px..1439px (`noexp-layout-v1-medium`)
 *   - `narrow`: < 1024px (single-pane mode; panel swap disabled)
 */

export type ViewportTier = "wide" | "medium" | "narrow";
export type PersistableTier = "wide" | "medium";
export type RegionId = "a" | "b";
export type PanelKind = "chat" | "workspace" | "side";
export type SidebarSide = "left" | "right";

export interface LayoutRegion {
  id: RegionId;
  /** Normalized percentage width (28..72); `regions[0].width + regions[1].width === 100`. */
  width: number;
}

export interface WorkspaceLayout {
  sidebar: {
    side: SidebarSide;
    width: number;
    open: boolean;
  };
  regions: [LayoutRegion, LayoutRegion];
  placement: {
    chat: RegionId;
    workspace: RegionId;
  };
}

const MIN_REGION_PCT = 28;
export const MAX_REGION_PCT = 72;
export const MIN_CHAT_WIDTH_PX = 360;
const MIN_SIDEBAR_PX = 200;
const MAX_SIDEBAR_PX = 420;
const DEFAULT_SIDEBAR_WIDTH = 264;

export function resolveViewportTier(viewportWidth: number): ViewportTier {
  if (!Number.isFinite(viewportWidth) || viewportWidth < 1024) {
    return "narrow";
  }
  if (viewportWidth >= 1440) {
    return "wide";
  }
  return "medium";
}

export function canSwapPanels(tier: ViewportTier): boolean {
  return tier !== "narrow";
}

export function layoutStorageKey(tier: PersistableTier): string {
  return `noexp-layout-v1-${tier}`;
}

export function createDefaultLayout(tier: ViewportTier): WorkspaceLayout {
  if (tier === "wide") {
    return {
      sidebar: { side: "left", width: DEFAULT_SIDEBAR_WIDTH, open: true },
      regions: [
        { id: "a", width: 56 },
        { id: "b", width: 44 },
      ],
      placement: { chat: "a", workspace: "b" },
    };
  }
  if (tier === "medium") {
    return {
      sidebar: { side: "left", width: DEFAULT_SIDEBAR_WIDTH, open: true },
      regions: [
        { id: "a", width: 54 },
        { id: "b", width: 46 },
      ],
      placement: { chat: "a", workspace: "b" },
    };
  }
  return {
    sidebar: { side: "left", width: DEFAULT_SIDEBAR_WIDTH, open: false },
    regions: [
      { id: "a", width: 50 },
      { id: "b", width: 50 },
    ],
    placement: { chat: "a", workspace: "b" },
  };
}

export function normalizeRegionWidths(aWidth: number, bWidth: number): [number, number] {
  const total = aWidth + bWidth;
  const rawPctA = total > 0 ? (aWidth / total) * 100 : 50;
  const clampedA = Math.round(
    Math.min(MAX_REGION_PCT, Math.max(MIN_REGION_PCT, rawPctA)),
  );
  return [clampedA, 100 - clampedA];
}

function isRegionId(value: unknown): value is RegionId {
  return value === "a" || value === "b";
}

function isSidebarSide(value: unknown): value is SidebarSide {
  return value === "left" || value === "right";
}

/**
 * Typed runtime parser/validator for `localStorage` layout JSON.
 * Never throws; falls back to tier defaults and logs a warning on any invalid payload.
 */
export function parseStoredLayout(
  raw: string | null,
  tier: PersistableTier,
  warn: (msg: string) => void = (msg) => logWarn("layout", "invalid_stored_layout", msg),
): WorkspaceLayout {
  const fallback = createDefaultLayout(tier);
  if (raw === null) {
    return fallback;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch (err) {
    warn(`[noexp/layout] invalid JSON in stored ${tier} layout; using default: ${parseAppError(err).message}`);
    return fallback;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    warn(`[noexp/layout] stored ${tier} layout is not a plain object; using default`);
    return fallback;
  }

  const obj = parsed as Record<string, unknown>;
  const sb = obj.sidebar as Record<string, unknown> | undefined;
  const regs = obj.regions;
  const pl = obj.placement as Record<string, unknown> | undefined;

  if (!sb || typeof sb !== "object" || Array.isArray(sb)) {
    warn(`[noexp/layout] stored ${tier} layout missing valid sidebar object; using default`);
    return fallback;
  }
  if (
    !isSidebarSide(sb.side) ||
    typeof sb.width !== "number" ||
    !Number.isFinite(sb.width) ||
    sb.width <= 0 ||
    typeof sb.open !== "boolean"
  ) {
    warn(`[noexp/layout] stored ${tier} layout has invalid sidebar fields; using default`);
    return fallback;
  }

  if (!Array.isArray(regs) || regs.length !== 2) {
    warn(`[noexp/layout] stored ${tier} layout regions must have length 2; using default`);
    return fallback;
  }
  const r0 = regs[0] as Record<string, unknown> | undefined;
  const r1 = regs[1] as Record<string, unknown> | undefined;
  if (
    !r0 ||
    !r1 ||
    r0.id !== "a" ||
    r1.id !== "b" ||
    typeof r0.width !== "number" ||
    typeof r1.width !== "number" ||
    !Number.isFinite(r0.width) ||
    !Number.isFinite(r1.width) ||
    r0.width <= 0 ||
    r1.width <= 0
  ) {
    warn(`[noexp/layout] stored ${tier} layout has invalid regions; using default`);
    return fallback;
  }

  if (!pl || typeof pl !== "object" || Array.isArray(pl)) {
    warn(`[noexp/layout] stored ${tier} layout missing valid placement; using default`);
    return fallback;
  }
  if (
    !isRegionId(pl.chat) ||
    !isRegionId(pl.workspace) ||
    pl.chat === pl.workspace
  ) {
    warn(`[noexp/layout] stored ${tier} layout has invalid placement; using default`);
    return fallback;
  }

  const [wA, wB] = normalizeRegionWidths(r0.width, r1.width);
  const clampedSidebar = Math.round(
    Math.min(MAX_SIDEBAR_PX, Math.max(MIN_SIDEBAR_PX, sb.width)),
  );
  return {
    sidebar: {
      side: sb.side,
      width: clampedSidebar,
      open: sb.open,
    },
    regions: [
      { id: "a", width: wA },
      { id: "b", width: wB },
    ],
    placement: {
      chat: pl.chat,
      workspace: pl.workspace,
    },
  };
}

export function readPersistedLayout(tier: ViewportTier): WorkspaceLayout {
  if (tier === "narrow" || typeof localStorage === "undefined") {
    return createDefaultLayout(tier);
  }
  try {
    const raw = localStorage.getItem(layoutStorageKey(tier));
    return parseStoredLayout(raw, tier);
  } catch (err) {
    logWarn("layout", `read_${tier}_layout_failed`, err);
    return createDefaultLayout(tier);
  }
}

export function writePersistedLayout(
  tier: ViewportTier,
  layout: WorkspaceLayout,
): void {
  if (tier === "narrow" || typeof localStorage === "undefined") {
    return;
  }
  try {
    localStorage.setItem(layoutStorageKey(tier), JSON.stringify(layout));
  } catch (err) {
    logWarn("layout", `persist_${tier}_layout_failed`, err);
  }
}

/**
 * M17 `swap()`: exchanges `placement.chat <-> placement.workspace` AND
 * exchanges `regions[0].width <-> regions[1].width`.
 */
export function swapLayoutPanels(layout: WorkspaceLayout): WorkspaceLayout {
  return {
    sidebar: { ...layout.sidebar },
    regions: [
      { id: "a", width: layout.regions[1].width },
      { id: "b", width: layout.regions[0].width },
    ],
    placement: {
      chat: layout.placement.workspace,
      workspace: layout.placement.chat,
    },
  };
}

export function flipSidebarSide(layout: WorkspaceLayout): WorkspaceLayout {
  return {
    sidebar: {
      ...layout.sidebar,
      side: layout.sidebar.side === "left" ? "right" : "left",
    },
    regions: [{ ...layout.regions[0] }, { ...layout.regions[1] }],
    placement: { ...layout.placement },
  };
}

export function resizeRegionsFromPointer(
  layout: WorkspaceLayout,
  containerLeft: number,
  containerWidth: number,
  clientX: number,
): WorkspaceLayout {
  if (!Number.isFinite(containerWidth) || containerWidth <= 0) {
    return layout;
  }
  const offset = clientX - containerLeft;
  const pctA = (offset / containerWidth) * 100;
  const [draggedA] = normalizeRegionWidths(pctA, 100 - pctA);
  // Keep chat readable in either placement, within the space available to both panes.
  const minChatPct = Math.min(MAX_REGION_PCT, Math.max(MIN_REGION_PCT, Math.ceil(MIN_CHAT_WIDTH_PX / containerWidth * 100)));
  const wA = layout.placement.chat === "a"
    ? Math.max(minChatPct, draggedA)
    : Math.min(100 - minChatPct, draggedA);
  return {
    sidebar: { ...layout.sidebar },
    regions: [
      { id: "a", width: wA },
      { id: "b", width: 100 - wA },
    ],
    placement: { ...layout.placement },
  };
}

export function shouldSwapOnHeaderDrop(
  panelRegion: RegionId,
  containerLeft: number,
  containerWidth: number,
  clientX: number,
): boolean {
  if (!Number.isFinite(containerWidth) || containerWidth <= 0) {
    return false;
  }
  const midline = containerLeft + containerWidth / 2;
  if (panelRegion === "a") {
    return clientX > midline;
  }
  return clientX < midline;
}
