/**
 * 职责：`createResourceStore` 与 `EntityDrawer` 共享原语的 `fast-check` 全称属性测试。
 * 边界与依赖：位于 `tests/props/`，通过 `bundleHarness` 加载真实 `src/core/createResourceStore.ts` 与 `src/ui/EntityDrawer.tsx`，零外部网络与零 mock。
 * 核心不变量/约束：`∀` 并发乱序完成的 `runLoad` 序列，仅最后发起的一代可落库状态与 `loading: false`；`∀` 表单校验文本 `formError` 与未编码原始异常，前者原样呈现于 `role="alert"` 而后者经 `describeErrorSummary` 脱敏。
 */
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import fc from "fast-check";
import { bundleHarness } from "../helpers/ssr.mjs";

const cacheRoot = path.resolve(".test-cache");
await mkdir(cacheRoot, { recursive: true });
const outDir = await mkdtemp(path.join(cacheRoot, "shared-primitives-prop-"));
test.after(() => rm(outDir, { recursive: true, force: true }));

const mod = await bundleHarness(outDir, "shared-primitives", [
  'export { createResourceStore } from "@/core/createResourceStore";',
  'export { EntityDrawer } from "@/ui/EntityDrawer";',
  'export { I18nProvider, createTranslator } from "@/core/i18n";',
], { liveZustand: true });

const en = mod.createTranslator("en");

function escapeHtml(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#x27;");
}

test("[PROP-RES-01] createResourceStore: for every concurrent load completion permutation, only the latest generation commits state and loading=false", async () => {
  await fc.assert(
    fc.asyncProperty(
      fc.array(
        fc.record({
          ok: fc.boolean(),
          value: fc.integer({ min: 1, max: 10_000 }),
        }),
        { minLength: 2, maxLength: 8 },
      ),
      fc.infiniteStream(fc.nat()),
      async (specs, rng) => {
        const deferreds = [];
        const useTestStore = mod.createResourceStore(({ runLoad }) => ({
          value: 0,
          loadNext: () =>
            runLoad(
              () =>
                new Promise((resolve, reject) => {
                  deferreds.push({ resolve, reject });
                }),
            ),
        }));

        const pending = specs.map(() => useTestStore.getState().loadNext());
        assert.equal(deferreds.length, specs.length);
        assert.equal(useTestStore.getState().loading, true);

        const order = specs.map((_, idx) => idx);
        for (let i = order.length - 1; i > 0; i--) {
          const j = rng.next().value % (i + 1);
          [order[i], order[j]] = [order[j], order[i]];
        }

        const lastIdx = specs.length - 1;
        let lastSettled = false;
        for (const idx of order) {
          const spec = specs[idx];
          if (spec.ok) deferreds[idx].resolve({ value: spec.value });
          else deferreds[idx].reject(new Error(`boom-${spec.value}`));
          await Promise.resolve();
          await Promise.resolve();
          if (idx === lastIdx) lastSettled = true;
          if (!lastSettled) {
            assert.equal(useTestStore.getState().loading, true, "stale load must not clear loading while latest is in flight");
            assert.equal(useTestStore.getState().value, 0, "stale load must not overwrite state");
            assert.equal(useTestStore.getState().error, null, "stale failure must not surface error");
          }
        }

        await Promise.all(pending);
        const finalState = useTestStore.getState();
        const latest = specs[lastIdx];
        assert.equal(finalState.loading, false);
        if (latest.ok) {
          assert.equal(finalState.value, latest.value);
          assert.equal(finalState.error, null);
        } else {
          assert.equal(finalState.value, 0);
          assert.ok(finalState.error instanceof Error);
        }
      },
    ),
    { numRuns: 60 },
  );
});

test("[PROP-DRW-01] EntityDrawer: localized formError renders verbatim in role=alert while raw uncoded errors sanitize to generic summary", () => {
  const safeAlpha = fc.stringMatching(/^[A-Za-z0-9 ,.:_-]{3,48}$/).filter((s) => s.trim().length >= 3);
  fc.assert(
    fc.property(safeAlpha, safeAlpha, (formMsg, rawInternalMsg) => {
      const renderDrawer = (props) =>
        renderToStaticMarkup(
          React.createElement(
            mod.I18nProvider,
            { initialLocale: "en" },
            React.createElement(mod.EntityDrawer, {
              open: true,
              embedded: true,
              onClose: () => {},
              title: "Test",
              ...props,
            }, React.createElement("div", null, "body")),
          ),
        );

      const withFormError = renderDrawer({ formError: formMsg, error: new Error(`internal_secret_${rawInternalMsg}`) });
      assert.ok(withFormError.includes('role="alert"'));
      assert.ok(withFormError.includes(escapeHtml(formMsg)), "formError must be preserved verbatim");
      assert.ok(!withFormError.includes(`internal_secret_${rawInternalMsg}`), "raw error must not leak");

      const withUncodedError = renderDrawer({ formError: null, error: `uncoded_${rawInternalMsg}` });
      assert.ok(withUncodedError.includes('role="alert"'));
      assert.ok(withUncodedError.includes(escapeHtml(en("error.generic.summary"))));
      assert.ok(!withUncodedError.includes(`uncoded_${rawInternalMsg}`), "uncoded string error must be sanitized");
    }),
    { numRuns: 50 },
  );
});
