/**
 * 职责：验证 `src/ui/useCommandList.ts` 无头键盘列表状态机的全部边界条件与不变量（UI-ERG-09）。
 * 边界与依赖：纯 Node 单测，通过 `tests/helpers/ssr.mjs` 加载真实 `useCommandList.ts`，无任何 mock 替代实现。
 * 核心不变量：返回索引要么为 `-1`（空列表或全禁用），要么严格落在 `[0, len)` 且对应项未禁用；`Enter` 绝不触发禁用项；IME 组合态绝不拦截按键。
 */
import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache/command-list-unit");
test.after(() => rm(outDir, { recursive: true, force: true }));

const mod = await bundleAndImport(outDir, "src/ui/useCommandList.ts", "useCommandList.mjs");

test("[UI-ERG-09] resolveCommandListIndex clamps on list shrink, skips disabled items, and returns -1 when empty or all disabled", () => {
  const isDisabled = (item) => Boolean(item.disabled);

  // Empty list
  assert.equal(mod.resolveCommandListIndex([], 0, isDisabled), -1);
  assert.equal(mod.resolveCommandListIndex([], 3, isDisabled), -1);

  // All disabled
  const allDisabled = [{ id: "a", disabled: true }, { id: "b", disabled: true }];
  assert.equal(mod.resolveCommandListIndex(allDisabled, 0, isDisabled), -1);
  assert.equal(mod.resolveCommandListIndex(allDisabled, 5, isDisabled), -1);

  // Initial index 0 disabled -> advances forward to first enabled
  const firstDisabled = [
    { id: "a", disabled: true },
    { id: "b", disabled: false },
    { id: "c", disabled: false },
  ];
  assert.equal(mod.resolveCommandListIndex(firstDisabled, 0, isDisabled), 1);

  // List shrink: requested index 5 -> clamps to last enabled
  const shrunk = [
    { id: "a", disabled: false },
    { id: "b", disabled: false },
    { id: "c", disabled: false },
  ];
  assert.equal(mod.resolveCommandListIndex(shrunk, 5, isDisabled), 2);

  // List shrink onto disabled tail -> finds nearest enabled above
  const shrunkDisabledTail = [
    { id: "a", disabled: false },
    { id: "b", disabled: false },
    { id: "c", disabled: true },
  ];
  assert.equal(mod.resolveCommandListIndex(shrunkDisabledTail, 5, isDisabled), 1);

  // Negative requested index recovers to first enabled
  assert.equal(mod.resolveCommandListIndex(firstDisabled, -1, isDisabled), 1);
});

test("[UI-ERG-09] stepCommandListIndex skips disabled items across ArrowDown/ArrowUp/Home/End and wraps cleanly", () => {
  const isDisabled = (item) => Boolean(item.disabled);
  const items = [
    { id: "0", disabled: true },
    { id: "1", disabled: false },
    { id: "2", disabled: true },
    { id: "3", disabled: false },
    { id: "4", disabled: true },
  ];

  assert.equal(mod.stepCommandListIndex(items, 1, "next", isDisabled), 3);
  assert.equal(mod.stepCommandListIndex(items, 3, "next", isDisabled), 1);
  assert.equal(mod.stepCommandListIndex(items, 1, "prev", isDisabled), 3);
  assert.equal(mod.stepCommandListIndex(items, 3, "prev", isDisabled), 1);
  assert.equal(mod.stepCommandListIndex(items, 3, "first", isDisabled), 1);
  assert.equal(mod.stepCommandListIndex(items, 1, "last", isDisabled), 3);

  // All disabled returns -1 for every direction
  const none = [{ id: "a", disabled: true }, { id: "b", disabled: true }];
  for (const move of ["next", "prev", "first", "last"]) {
    assert.equal(mod.stepCommandListIndex(none, 0, move, isDisabled), -1);
  }
});

test("[UI-ERG-09] applyCommandListKeyDown ignores disabled items on Enter and guards IME composition", () => {
  const isDisabled = (item) => Boolean(item.disabled);
  const items = [
    { id: "a", disabled: true },
    { id: "b", disabled: false },
    { id: "c", disabled: true },
  ];

  const mkEvent = (key, extra = {}) => {
    let prevented = false;
    return {
      key,
      preventDefault() { prevented = true; },
      get prevented() { return prevented; },
      ...extra,
    };
  };

  // Enter on disabled index never fires onSelect
  const selected = [];
  const enterOnDisabled = mkEvent("Enter");
  mod.applyCommandListKeyDown(enterOnDisabled, {
    items,
    activeIndex: 0,
    isDisabled,
    onSelect: (item) => selected.push(item.id),
  });
  assert.deepEqual(selected, []);

  // Enter on all-disabled list (activeIndex = -1) never fires onSelect
  const allDisabled = [{ id: "x", disabled: true }];
  const enterOnAllDisabled = mkEvent("Enter");
  mod.applyCommandListKeyDown(enterOnAllDisabled, {
    items: allDisabled,
    activeIndex: -1,
    isDisabled,
    onSelect: (item) => selected.push(item.id),
  });
  assert.deepEqual(selected, []);

  // Enter on enabled active item fires onSelect once
  const enterOk = mkEvent("Enter");
  const resOk = mod.applyCommandListKeyDown(enterOk, {
    items,
    activeIndex: 1,
    isDisabled,
    onSelect: (item) => selected.push(item.id),
  });
  assert.equal(enterOk.prevented, true);
  assert.equal(resOk.handled, true);
  assert.deepEqual(selected, ["b"]);

  // IME composing events must be ignored completely (no preventDefault, no onSelect)
  for (const imeExtra of [{ isComposing: true }, { keyCode: 229 }, { key: "Process" }]) {
    const imeEvent = mkEvent(imeExtra.key ?? "Enter", imeExtra);
    const imeRes = mod.applyCommandListKeyDown(imeEvent, {
      items,
      activeIndex: 1,
      isDisabled,
      onSelect: (item) => selected.push(item.id),
    });
    assert.equal(imeRes.handled, false);
    assert.equal(imeEvent.prevented, false);
  }
  assert.deepEqual(selected, ["b"]);
});

test("[UI-ERG-09] property sweep: index invariants hold across 150 randomized lists, shrinks, and move sequences", () => {
  // Deterministic PRNG (mulberry32) so failures are 100% reproducible.
  let seed = 0x20261204;
  const rand = () => {
    seed |= 0;
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const isDisabled = (item) => item.disabled;
  const moves = ["next", "prev", "first", "last"];

  for (let trial = 0; trial < 150; trial += 1) {
    const len = Math.floor(rand() * 12);
    let items = Array.from({ length: len }, (_, i) => ({ id: i, disabled: rand() < 0.45 }));
    let idx = mod.resolveCommandListIndex(items, Math.floor(rand() * 16) - 2, isDisabled);

    const checkInvariant = (list, current) => {
      const anyEnabled = list.some((it) => !it.disabled);
      if (!anyEnabled) {
        assert.equal(current, -1);
      } else {
        assert.ok(current >= 0 && current < list.length, `index ${current} out of range for len ${list.length}`);
        assert.equal(list[current].disabled, false, `index ${current} must not point to disabled item`);
      }
    };

    checkInvariant(items, idx);

    for (let step = 0; step < 10; step += 1) {
      if (rand() < 0.3 && items.length > 0) {
        // Shrink list dynamically
        const nextLen = Math.floor(rand() * items.length);
        items = items.slice(0, nextLen);
        idx = mod.resolveCommandListIndex(items, idx, isDisabled);
        checkInvariant(items, idx);
      } else {
        const move = moves[Math.floor(rand() * moves.length)];
        idx = mod.stepCommandListIndex(items, idx, move, isDisabled);
        checkInvariant(items, idx);
      }

      // Enter must NEVER fire on a disabled item
      let fired = null;
      mod.applyCommandListKeyDown(
        { key: "Enter", preventDefault() {} },
        { items, activeIndex: idx, isDisabled, onSelect: (item) => { fired = item; } },
      );
      if (fired !== null) {
        assert.equal(fired.disabled, false);
      }
    }
  }
});
