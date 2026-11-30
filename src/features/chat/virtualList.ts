import type { MessageNode } from "@/core/bindings";

export const DEFAULT_OVERSCAN_ITEMS = 4;
export const DEFAULT_MESSAGE_GAP_PX = 24;
export const DEFAULT_MIN_MESSAGE_HEIGHT_PX = 84;

/**
 * Estimates initial pixel height of an unmeasured message so scrollbar sizing
 * and virtual window math remain smooth before ResizeObserver measures DOM height.
 */
export function estimateMessageHeight(
  msg: Pick<MessageNode, "content" | "reasoning" | "attachments">,
): number {
  const content = msg.content ?? "";
  const explicitLines = content.split("\n").length;
  const wrappedLines = Math.ceil(content.length / 78);
  const lineCount = Math.max(explicitLines, wrappedLines);
  let height = DEFAULT_MIN_MESSAGE_HEIGHT_PX + Math.min(lineCount, 48) * 22;
  if (msg.reasoning && msg.reasoning.length > 0) {
    height += 64;
  }
  if (msg.attachments && msg.attachments.length > 0) {
    height += 108;
  }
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

/**
 * Computes the bounded slice of message indices visible inside the viewport
 * using O(log N) binary search over variable-height prefix offsets (C-04).
 */
export function computeVirtualWindow({
  itemIds,
  estimatedHeights,
  measuredHeights,
  scrollTop,
  viewportHeight,
  overscan = DEFAULT_OVERSCAN_ITEMS,
  gapPx = DEFAULT_MESSAGE_GAP_PX,
  stickyBottom = false,
  pinnedIndex = null,
}: VirtualWindowParams): VirtualWindowResult {
  const count = itemIds.length;
  if (count === 0) {
    return {
      startIndex: 0,
      endIndex: -1,
      visibleIndices: [],
      topSpacerPx: 0,
      bottomSpacerPx: 0,
      totalHeight: 0,
    };
  }

  const safeViewport = Math.max(240, viewportHeight || 720);
  const safeOverscan = Math.max(0, Math.trunc(overscan));
  const offsets = new Float64Array(count + 1);

  for (let i = 0; i < count; i++) {
    const measured = measuredHeights.get(itemIds[i]);
    const rawH =
      typeof measured === "number" && measured > 0
        ? measured
        : (estimatedHeights[i] ?? DEFAULT_MIN_MESSAGE_HEIGHT_PX);
    const itemHeight = Math.max(40, rawH);
    const stride = i < count - 1 ? itemHeight + gapPx : itemHeight;
    offsets[i + 1] = offsets[i] + stride;
  }

  const totalHeight = offsets[count];
  const effectiveScrollTop = stickyBottom
    ? Math.max(0, totalHeight - safeViewport)
    : Math.max(0, Math.min(scrollTop, Math.max(0, totalHeight - safeViewport)));
  const viewBottom = effectiveScrollTop + safeViewport;

  // Binary search first index whose bottom offset > effectiveScrollTop
  let lo = 0;
  let hi = count - 1;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (offsets[mid + 1] <= effectiveScrollTop) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  const firstVisible = lo;

  // Binary search last index whose top offset < viewBottom
  lo = firstVisible;
  hi = count - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >>> 1;
    if (offsets[mid] < viewBottom) {
      lo = mid;
    } else {
      hi = mid - 1;
    }
  }
  const lastVisible = lo;

  const startIndex = Math.max(0, firstVisible - safeOverscan);
  let endIndex = Math.min(count - 1, lastVisible + safeOverscan);
  if (stickyBottom) {
    endIndex = count - 1;
  }

  const visibleIndices: number[] = [];
  for (let i = startIndex; i <= endIndex; i++) {
    visibleIndices.push(i);
  }
  if (
    typeof pinnedIndex === "number" &&
    pinnedIndex >= 0 &&
    pinnedIndex < count &&
    (pinnedIndex < startIndex || pinnedIndex > endIndex)
  ) {
    if (pinnedIndex < startIndex) {
      visibleIndices.unshift(pinnedIndex);
    } else {
      visibleIndices.push(pinnedIndex);
    }
  }

  const topSpacerPx = offsets[startIndex];
  const renderedEndOffset = offsets[endIndex + 1];
  const bottomSpacerPx = Math.max(0, totalHeight - renderedEndOffset);

  return {
    startIndex,
    endIndex,
    visibleIndices,
    topSpacerPx,
    bottomSpacerPx,
    totalHeight,
  };
}

/**
 * Computes the vertical scroll offset (px) to the top of `targetIndex`
 * using the same measured/estimated height model as `computeVirtualWindow`.
 */
export function computeItemScrollOffset({
  itemIds,
  estimatedHeights,
  measuredHeights,
  targetIndex,
  gapPx = DEFAULT_MESSAGE_GAP_PX,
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
    const measured = measuredHeights.get(itemIds[i]);
    const rawH =
      typeof measured === "number" && measured > 0
        ? measured
        : (estimatedHeights[i] ?? DEFAULT_MIN_MESSAGE_HEIGHT_PX);
    offset += Math.max(40, rawH) + gapPx;
  }
  return offset;
}
