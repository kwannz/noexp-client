/**
 * 职责：可变高消息列表的像素高度估算、前缀和二分查找虚拟窗口计算（O(log N)）与定位偏移计算。
 * 边界与依赖：归属 `src/features/chat/` 纯算法模块，仅依赖 `@/core/bindings` 类型。
 * 核心不变量/约束：高亮定位项（`pinnedIndex`）即使在可视窗口外也强制保留在 `visibleIndices` 中。
 */
import type { MessageNode } from "@/core/bindings";

export const DEFAULT_OVERSCAN_ITEMS = 4;
export const DEFAULT_MESSAGE_GAP_PX = 24;
const DEFAULT_MIN_MESSAGE_HEIGHT_PX = 84;

export function estimateMessageHeight(msg: Pick<MessageNode, "content" | "reasoning" | "attachments">): number {
  const content = msg.content ?? "";
  const lineCount = Math.max(content.split("\n").length, Math.ceil(content.length / 78));
  let height = DEFAULT_MIN_MESSAGE_HEIGHT_PX + Math.min(lineCount, 48) * 22;
  if (msg.reasoning && msg.reasoning.length > 0) height += 64;
  if (msg.attachments && msg.attachments.length > 0) height += 108;
  return Math.max(DEFAULT_MIN_MESSAGE_HEIGHT_PX, height);
}

export interface VirtualWindowParams {
  itemIds: ReadonlyArray<string>;
  estimatedHeights: ReadonlyArray<number>;
  measuredHeights: ReadonlyMap<string, number>;
  scrollTop: number;
  viewportHeight: number;
  overscan?: number;
  gapPx?: number;
  stickyBottom?: boolean;
  pinnedIndex?: number | null;
}

export interface VirtualWindowResult {
  startIndex: number;
  endIndex: number;
  visibleIndices: number[];
  topSpacerPx: number;
  bottomSpacerPx: number;
  totalHeight: number;
}

function resolveHeight(id: string, fallback: number | undefined, measured: ReadonlyMap<string, number>): number {
  const m = measured.get(id);
  return Math.max(40, typeof m === "number" && m > 0 ? m : (fallback ?? DEFAULT_MIN_MESSAGE_HEIGHT_PX));
}

export function computeVirtualWindow({
  itemIds, estimatedHeights, measuredHeights, scrollTop, viewportHeight,
  overscan = DEFAULT_OVERSCAN_ITEMS, gapPx = DEFAULT_MESSAGE_GAP_PX, stickyBottom = false, pinnedIndex = null,
}: VirtualWindowParams): VirtualWindowResult {
  const count = itemIds.length;
  if (count === 0) return { startIndex: 0, endIndex: -1, visibleIndices: [], topSpacerPx: 0, bottomSpacerPx: 0, totalHeight: 0 };

  const safeViewport = Math.max(240, viewportHeight || 720);
  const safeOverscan = Math.max(0, Math.trunc(overscan));
  const offsets = new Float64Array(count + 1);
  for (let i = 0; i < count; i++) {
    const h = resolveHeight(itemIds[i], estimatedHeights[i], measuredHeights);
    offsets[i + 1] = offsets[i] + (i < count - 1 ? h + gapPx : h);
  }

  const totalHeight = offsets[count];
  const maxScroll = Math.max(0, totalHeight - safeViewport);
  const effectiveScrollTop = stickyBottom ? maxScroll : Math.max(0, Math.min(scrollTop, maxScroll));
  const viewBottom = effectiveScrollTop + safeViewport;

  let lo = 0;
  let hi = count - 1;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (offsets[mid + 1] <= effectiveScrollTop) lo = mid + 1;
    else hi = mid;
  }
  const firstVisible = lo;

  lo = firstVisible;
  hi = count - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >>> 1;
    if (offsets[mid] < viewBottom) lo = mid;
    else hi = mid - 1;
  }

  const startIndex = Math.max(0, firstVisible - safeOverscan);
  const endIndex = stickyBottom ? count - 1 : Math.min(count - 1, lo + safeOverscan);
  const visibleIndices: number[] = [];
  for (let i = startIndex; i <= endIndex; i++) visibleIndices.push(i);
  if (typeof pinnedIndex === "number" && pinnedIndex >= 0 && pinnedIndex < count && (pinnedIndex < startIndex || pinnedIndex > endIndex)) {
    if (pinnedIndex < startIndex) visibleIndices.unshift(pinnedIndex);
    else visibleIndices.push(pinnedIndex);
  }

  return {
    startIndex, endIndex, visibleIndices,
    topSpacerPx: offsets[startIndex],
    bottomSpacerPx: Math.max(0, totalHeight - offsets[endIndex + 1]),
    totalHeight,
  };
}

export function computeItemScrollOffset({
  itemIds, estimatedHeights, measuredHeights, targetIndex, gapPx = DEFAULT_MESSAGE_GAP_PX,
}: {
  itemIds: ReadonlyArray<string>;
  estimatedHeights: ReadonlyArray<number>;
  measuredHeights: ReadonlyMap<string, number>;
  targetIndex: number;
  gapPx?: number;
}): number {
  const clamped = Math.max(0, Math.min(targetIndex, itemIds.length - 1));
  let offset = 0;
  for (let i = 0; i < clamped; i++) {
    offset += resolveHeight(itemIds[i], estimatedHeights[i], measuredHeights) + gapPx;
  }
  return offset;
}
