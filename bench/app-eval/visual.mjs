// 职责：实测双尺寸三语布局、导航、设置居中及通知空状态并保存截图。
// 边界与依赖：使用生产前端和真实服务，输入由 Chromium 协议投递。
// 核心不变量：每个页面实际打开后检查；异常、溢出和缺失控件直接失败。
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { clickElement, composer, navigate, output, pressKey, screenshot, typeText, until, withApp } from "./fixture.mjs";

async function layout(page) {
  return page.evaluate(`(() => {
    const text = document.body.innerText;
    const rect = document.querySelector('[data-testid=settings-modal]')?.getBoundingClientRect();
    return {
      width: innerWidth, height: innerHeight, scrollWidth: document.documentElement.scrollWidth,
      centerError: rect ? { x: Math.abs(rect.x + rect.width / 2 - innerWidth / 2), y: Math.abs(rect.y + rect.height / 2 - innerHeight / 2) } : null,
      nakedKeys: text.match(/\\b(?:settings|common|sidebar|notifications|composer)\\.[a-zA-Z][a-zA-Z.]+/g) ?? [],
      internalTerms: text.match(/\\b(?:AskGate|AppContext|SlotRecord|stop_epoch|RpcInboundFrame|pi-agent|Local HTTP Shell|Tauri Native)\\b|Tauri 原生|Web 实时代理|Web 即時代理/g) ?? [],
      railWidth: document.querySelector('[data-testid=sidebar-rail]')?.getBoundingClientRect().width ?? null,
      balanceVisible: !!document.querySelector('[data-testid=topnav-balance-pill]')?.checkVisibility(),
    };
  })()`);
}

function assertLayout(state) {
  assert.ok(state.scrollWidth <= state.width, `horizontal overflow: ${JSON.stringify(state)}`);
  assert.deepEqual(state.nakedKeys, []);
  assert.deepEqual(state.internalTerms, []);
  if (state.centerError) {
    assert.ok(state.centerError.x < 2 && state.centerError.y < 2, `settings center: ${JSON.stringify(state.centerError)}`);
  }
}

export async function visualMatrix() {
  const observations = [];
  try {
    return await withApp("visual", async (app) => {
      const { page } = app;
      for (const viewport of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
        for (const locale of ["en", "zh-CN", "zh-TW"]) {
          await navigate(app, locale, "/", viewport);
          const prefix = `${locale}-${viewport.width}x${viewport.height}`;
          const capture = async (view) => {
            process.stdout.write(`[app-eval visual] ${prefix} ${view}\n`);
            const state = await layout(page);
            const image = await screenshot(page, `${prefix}-${view}`);
            observations.push({ locale, viewport, view, state, image });
            assertLayout(state);
            return state;
          };
          await capture("home");
          const narrow = viewport.width < 768;
          const [hide, toggle] = {
            en: ["Hide sidebar (⌘B)", "Toggle sidebar"],
            "zh-CN": ["收起侧边栏 (⌘B)", "切换侧边栏"],
            "zh-TW": ["隱藏側邊欄 (⌘B)", "切換側邊欄"],
          }[locale];
          if (narrow) {
            await clickElement(page, `header button[aria-label="${toggle}"]`);
            await until(() => page.evaluate("!!document.querySelector('aside [data-tool-entry=settings]')?.checkVisibility()"), "narrow sidebar overlay opens");
          } else {
            if (!await page.evaluate("!!document.querySelector('[data-testid=sidebar-rail]')")) await clickElement(page, `button[aria-label="${hide}"]`);
            await until(() => page.evaluate("document.querySelector('[data-testid=sidebar-rail]')?.getBoundingClientRect().width === 50"), "collapsed rail width is exactly 50px");
            assert.equal((await capture("rail")).railWidth, 50);
          }
          await clickElement(page, '[data-tool-entry=settings]');
          await until(async () => {
            const state = await layout(page);
            return state.centerError && state.centerError.x < 2 && state.centerError.y < 2;
          }, "settings animation settles at the viewport center");
          await capture("settings");
          await pressKey(page, "Escape", "Escape");
          await until(() => page.evaluate("!document.querySelector('[data-testid=settings-modal]')"), "settings dismissed");
          if (narrow) await pressKey(page, "Escape", "Escape");
          await clickElement(page, '[data-testid=notifications-trigger]');
          await until(() => page.evaluate("!!document.querySelector('[data-testid=notifications-popover]')"), "notification bell opens");
          await capture("notifications");
          await pressKey(page, "Escape", "Escape");
          for (const [entry, route] of [["roles", "/apps"], ["plugins", "/integrations"], ["skills", "/skills"]]) {
            if (narrow) await navigate(app, locale, route, viewport);
            else await clickElement(page, `[data-testid=sidebar-rail] [data-tool-entry=${entry}]`);
            await until(() => page.evaluate(`location.pathname === ${JSON.stringify(route)} && !!document.querySelector('[data-testid=entity-view]')`), `real ${route} page`);
            await capture(entry);
          }
        }
      }
      return { combinations: 6, observations };
    });
  } finally {
    await writeFile(path.join(output, "visual-observations.json"), JSON.stringify(observations, null, 2));
  }
}

export { settingsDraftReload } from "../../tests/helpers/settingsDraft.mjs";
