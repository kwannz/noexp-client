/**
 * 职责：双区域自适应工作台布局模型（宽/中/窄三档视口断点、面板交换与侧栏翻转纯变换、`localStorage` 持久化校验）。
 * 边界与依赖：仅依赖 `@/core/{errors,log}`，零 UI 依赖。
 * 核心不变量/约束：两区域宽度和恒为 `100` 且任一侧不低于 `28%`、聊天区像素不低于 `360px`；损坏 JSON 静默回退默认布局并记录告警，零 `as` 断言。
 */
import { parseAppError } from "@/core/errors";
import { logWarn } from "@/core/log";

export type SplitPaneTab = "files" | "browser" | "preview" | "terminal" | "review" | "desktop";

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

export type ViewportTier = "wide" | "medium" | "narrow";
export type PersistableTier = "wide" | "medium";
export type RegionId = "a" | "b";
export type PanelKind = "chat" | "workspace" | "side";
export type SidebarSide = "left" | "right";

export interface LayoutRegion {
  id: RegionId;
  width: number;
}

export interface WorkspaceLayout {
  sidebar: { side: SidebarSide; width: number; open: boolean };
  regions: [LayoutRegion, LayoutRegion];
  placement: { chat: RegionId; workspace: RegionId };
}

const MIN_REGION_PCT = 28;
export const MAX_REGION_PCT = 72;
export const MIN_CHAT_WIDTH_PX = 360;
const MIN_SIDEBAR_PX = 200;
const MAX_SIDEBAR_PX = 420;
const DEFAULT_SIDEBAR_WIDTH = 232;

export function resolveViewportTier(viewportWidth: number): ViewportTier {
  if (!Number.isFinite(viewportWidth) || viewportWidth < 1024) return "narrow";
  return viewportWidth >= 1440 ? "wide" : "medium";
}

export function canSwapPanels(tier: ViewportTier): boolean {
  return tier !== "narrow";
}

export function layoutStorageKey(tier: PersistableTier): string {
  return `noexp-layout-v1-${tier}`;
}

export function createDefaultLayout(tier: ViewportTier): WorkspaceLayout {
  const wA = tier === "wide" ? 56 : tier === "medium" ? 54 : 50;
  return {
    sidebar: { side: "left", width: DEFAULT_SIDEBAR_WIDTH, open: tier !== "narrow" },
    regions: [
      { id: "a", width: wA },
      { id: "b", width: 100 - wA },
    ],
    placement: { chat: "a", workspace: "b" },
  };
}

export function normalizeRegionWidths(aWidth: number, bWidth: number): [number, number] {
  const total = aWidth + bWidth;
  const rawPctA = total > 0 ? (aWidth / total) * 100 : 50;
  const clampedA = Math.round(Math.min(MAX_REGION_PCT, Math.max(MIN_REGION_PCT, rawPctA)));
  return [clampedA, 100 - clampedA];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function isRegionId(value: unknown): value is RegionId {
  return value === "a" || value === "b";
}

function isSidebarSide(value: unknown): value is SidebarSide {
  return value === "left" || value === "right";
}

function isPosFinite(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value > 0;
}

export function parseStoredLayout(
  raw: string | null,
  tier: PersistableTier,
  warn: (msg: string) => void = (msg) => logWarn("layout", "invalid_stored_layout", msg),
): WorkspaceLayout {
  const fallback = createDefaultLayout(tier);
  if (raw === null) return fallback;
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch (err) {
    warn(`[noexp/layout] invalid JSON in stored ${tier} layout; using default: ${parseAppError(err).message}`);
    return fallback;
  }
  if (!isRecord(parsed)) {
    warn(`[noexp/layout] stored ${tier} layout is not a plain object; using default`);
    return fallback;
  }
  const { sidebar: sb, regions: regs, placement: pl } = parsed;
  if (!isRecord(sb) || !isSidebarSide(sb.side) || !isPosFinite(sb.width) || typeof sb.open !== "boolean") {
    warn(`[noexp/layout] stored ${tier} layout has invalid sidebar; using default`);
    return fallback;
  }
  if (!Array.isArray(regs) || regs.length !== 2 || !isRecord(regs[0]) || !isRecord(regs[1])) {
    warn(`[noexp/layout] stored ${tier} layout regions must have length 2; using default`);
    return fallback;
  }
  const [r0, r1] = regs;
  if (r0.id !== "a" || r1.id !== "b" || !isPosFinite(r0.width) || !isPosFinite(r1.width)) {
    warn(`[noexp/layout] stored ${tier} layout has invalid regions; using default`);
    return fallback;
  }
  if (!isRecord(pl) || !isRegionId(pl.chat) || !isRegionId(pl.workspace) || pl.chat === pl.workspace) {
    warn(`[noexp/layout] stored ${tier} layout has invalid placement; using default`);
    return fallback;
  }

  const [wA, wB] = normalizeRegionWidths(r0.width, r1.width);
  const clampedSidebar = Math.round(Math.min(MAX_SIDEBAR_PX, Math.max(MIN_SIDEBAR_PX, sb.width)));
  return {
    sidebar: { side: sb.side, width: clampedSidebar, open: sb.open },
    regions: [
      { id: "a", width: wA },
      { id: "b", width: wB },
    ],
    placement: { chat: pl.chat, workspace: pl.workspace },
  };
}

export function readPersistedLayout(tier: ViewportTier): WorkspaceLayout {
  if (tier === "narrow" || typeof localStorage === "undefined") return createDefaultLayout(tier);
  try {
    return parseStoredLayout(localStorage.getItem(layoutStorageKey(tier)), tier);
  } catch (err) {
    logWarn("layout", `read_${tier}_layout_failed`, err);
    return createDefaultLayout(tier);
  }
}

export function writePersistedLayout(tier: ViewportTier, layout: WorkspaceLayout): void {
  if (tier === "narrow" || typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(layoutStorageKey(tier), JSON.stringify(layout));
  } catch (err) {
    logWarn("layout", `persist_${tier}_layout_failed`, err);
  }
}

export function swapLayoutPanels(layout: WorkspaceLayout): WorkspaceLayout {
  return {
    sidebar: { ...layout.sidebar },
    regions: [
      { id: "a", width: layout.regions[1].width },
      { id: "b", width: layout.regions[0].width },
    ],
    placement: { chat: layout.placement.workspace, workspace: layout.placement.chat },
  };
}

export function flipSidebarSide(layout: WorkspaceLayout): WorkspaceLayout {
  return {
    sidebar: { ...layout.sidebar, side: layout.sidebar.side === "left" ? "right" : "left" },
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
  if (!Number.isFinite(containerWidth) || containerWidth <= 0) return layout;
  const pctA = ((clientX - containerLeft) / containerWidth) * 100;
  const [draggedA] = normalizeRegionWidths(pctA, 100 - pctA);
  const minChatPct = Math.min(MAX_REGION_PCT, Math.max(MIN_REGION_PCT, Math.ceil((MIN_CHAT_WIDTH_PX / containerWidth) * 100)));
  const wA = layout.placement.chat === "a" ? Math.max(minChatPct, draggedA) : Math.min(100 - minChatPct, draggedA);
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
  if (!Number.isFinite(containerWidth) || containerWidth <= 0) return false;
  const midline = containerLeft + containerWidth / 2;
  return panelRegion === "a" ? clientX > midline : clientX < midline;
}
