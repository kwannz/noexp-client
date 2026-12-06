/**
 * 职责：沉淀 `combobox`/`listbox`/`aria-activedescendant` 无头键盘列表状态机与 `CommandPaletteAction` 类型，供 `GlobalSearch` 与 `ModelCommandPalette` 共用（UI-ERG-09）。
 * 边界与依赖：位于 `src/ui/` 共享基础层，仅依赖 `react` 与 `@/ui/ime`，严禁反向依赖 `src/app/*` 或 `src/features/*`。
 * 核心不变量/约束：派生 `activeIndex` 严格满足「空列表或全禁用时为 `-1`，否则落在 `[0, items.length)` 且对应项未禁用」；`Enter` 绝不触发禁用项；IME 组合态按键完全放行。
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { isImeComposing, type KeyboardEventLike } from "@/ui/ime";

export interface CommandPaletteAction {
  id: string;
  label: string;
  keywords: string[];
  shortcut?: string;
  icon?: ReactNode;
  onRun: () => void;
}

export type CommandListMove = "next" | "prev" | "first" | "last";

export interface CommandListKeyEventLike extends KeyboardEventLike {
  key: string;
  shiftKey?: boolean;
  altKey?: boolean;
  ctrlKey?: boolean;
  metaKey?: boolean;
  preventDefault: () => void;
}

export interface CommandListKeyDownOptions<T> {
  items: readonly T[];
  activeIndex: number;
  isDisabled?: (item: T, index: number) => boolean;
  onSelect: (item: T, index: number) => void;
}

export interface CommandListKeyDownResult {
  handled: boolean;
  nextIndex: number;
}

/**
 * 将请求索引夹紧到合法且未禁用的位置；列表为空或全部项被禁用时返回 `-1`。
 * 列表缩容越界时优先向前回退到最近的可用项；否则（如初始索引 0 被禁用）向前推进到首个可用项。
 */
export function resolveCommandListIndex<T>(
  items: readonly T[],
  requestedIndex: number,
  isDisabled?: (item: T, index: number) => boolean,
): number {
  const len = items.length;
  if (len === 0) return -1;
  const clamped = Math.min(Math.max(requestedIndex, 0), len - 1);
  if (!isDisabled?.(items[clamped], clamped)) return clamped;

  if (requestedIndex >= len) {
    for (let i = clamped - 1; i >= 0; i -= 1) {
      if (!isDisabled(items[i], i)) return i;
    }
  }
  for (let offset = 1; offset < len; offset += 1) {
    const candidate = (clamped + offset) % len;
    if (!isDisabled(items[candidate], candidate)) return candidate;
  }
  return -1;
}

/**
 * 在未禁用项之间移动焦点索引，自动跳过禁用项并在首尾循环（`Home`/`End` 跳至首尾可用项）。
 */
export function stepCommandListIndex<T>(
  items: readonly T[],
  currentIndex: number,
  move: CommandListMove,
  isDisabled?: (item: T, index: number) => boolean,
): number {
  const len = items.length;
  if (len === 0) return -1;
  const enabled = (idx: number) => !isDisabled?.(items[idx], idx);

  if (move === "first") {
    for (let i = 0; i < len; i += 1) {
      if (enabled(i)) return i;
    }
    return -1;
  }
  if (move === "last") {
    for (let i = len - 1; i >= 0; i -= 1) {
      if (enabled(i)) return i;
    }
    return -1;
  }

  const delta = move === "next" ? 1 : -1;
  const start = currentIndex >= 0 && currentIndex < len
    ? currentIndex
    : move === "next" ? -1 : len;

  for (let step = 1; step <= len; step += 1) {
    const candidate = ((start + delta * step) % len + len) % len;
    if (enabled(candidate)) return candidate;
  }
  return -1;
}

/**
 * 纯键盘事件转移器：处理 `ArrowDown`/`ArrowUp`/`Home`/`End`/`Enter` 并守卫 IME 组合态。
 */
export function applyCommandListKeyDown<T>(
  event: CommandListKeyEventLike,
  options: CommandListKeyDownOptions<T>,
): CommandListKeyDownResult {
  const { items, activeIndex, isDisabled, onSelect } = options;
  if (isImeComposing(event)) {
    return { handled: false, nextIndex: activeIndex };
  }

  if (event.key === "ArrowDown") {
    event.preventDefault();
    return { handled: true, nextIndex: stepCommandListIndex(items, activeIndex, "next", isDisabled) };
  }
  if (event.key === "ArrowUp") {
    event.preventDefault();
    return { handled: true, nextIndex: stepCommandListIndex(items, activeIndex, "prev", isDisabled) };
  }
  if (event.key === "Home" && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey) {
    event.preventDefault();
    return { handled: true, nextIndex: stepCommandListIndex(items, activeIndex, "first", isDisabled) };
  }
  if (event.key === "End" && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey) {
    event.preventDefault();
    return { handled: true, nextIndex: stepCommandListIndex(items, activeIndex, "last", isDisabled) };
  }
  if (event.key === "Enter") {
    event.preventDefault();
    if (activeIndex >= 0 && activeIndex < items.length && !isDisabled?.(items[activeIndex], activeIndex)) {
      onSelect(items[activeIndex], activeIndex);
    }
    return { handled: true, nextIndex: activeIndex };
  }
  return { handled: false, nextIndex: activeIndex };
}

export interface UseCommandListOptions<T> {
  items: readonly T[];
  isDisabled?: (item: T, index: number) => boolean;
  onSelect: (item: T, index: number) => void;
}

export interface UseCommandListReturn {
  activeIndex: number;
  setActiveIndex: (index: number) => void;
  handleKeyDown: (event: KeyboardEvent<HTMLElement>) => void;
  activeOptionId: string | undefined;
  listId: string;
  listRef: RefObject<HTMLDivElement>;
  optionId: (index: number) => string;
}

export function useCommandList<T>({
  items,
  isDisabled,
  onSelect,
}: UseCommandListOptions<T>): UseCommandListReturn {
  const [rawIndex, setRawIndex] = useState(0);
  const listId = useId();
  const listRef = useRef<HTMLDivElement>(null);

  const activeIndex = resolveCommandListIndex(items, rawIndex, isDisabled);

  // 列表动态缩容时同步收敛内部状态，避免后续列表扩容后跳回过期的高索引。
  useEffect(() => {
    if (activeIndex >= 0 && rawIndex >= items.length) {
      setRawIndex(activeIndex);
    }
  }, [activeIndex, rawIndex, items.length]);

  useEffect(() => {
    if (activeIndex < 0) return;
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, items]);

  const optionId = (index: number) => `${listId}-${index}`;
  const activeOptionId = activeIndex >= 0 ? optionId(activeIndex) : undefined;

  const handleKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const result = applyCommandListKeyDown(event, { items, activeIndex, isDisabled, onSelect });
    if (result.handled && result.nextIndex !== activeIndex && result.nextIndex >= 0) {
      setRawIndex(result.nextIndex);
    }
  };

  return {
    activeIndex,
    setActiveIndex: setRawIndex,
    handleKeyDown,
    activeOptionId,
    listId,
    listRef,
    optionId,
  };
}
