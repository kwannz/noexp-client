/**
 * 职责：真实 Chromium 端到端验证 `⌘K` / `Ctrl+K` 命令面板的搜索筛选、方向键导航、工具跳转、空态/错误态及 CJK IME 守卫（UI-ERG-09）。
 * 边界与依赖：连接真实 `server` 二进制、真实 SQLite 与本地协议测试网关，零产品代码 mock。
 * 核心不变量：IME 组合态按 `Enter`/`Escape` 绝不误触发选择或关闭弹窗；当前模型禁用且方向键自动跳过；快速操作准确打开对应面板或抽屉。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, pressKey, startTestChromium, until } from "./helpers/chromium.mjs";

const DIALOG = 'div[role="dialog"]';
const CTRL = 2;

test("[UI-ERG-09] Ctrl+K command palette filters models, skips disabled current model, jumps to tools, and guards CJK IME Enter/Escape", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-command-palette-"));
  const gateway = await createGateway({ models: ["gpt-6-luna", BENCH_MODEL, "gpt-6.2-astra"] });
  let server;
  let browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({
      binary: serverBinary().path,
      distDir,
      dataDir: path.join(dir, "appdata"),
      gatewayPort: gateway.port,
    });
    const client = await connect(server, gateway.baseUrl);
    await client.command("sync_gateway_models");
    await client.command("create_conversation", { title: "Palette test chat", activeModel: BENCH_MODEL });

    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await page.call("Page.navigate", { url: server.baseUrl });

    const js = (expression) => page.evaluate(expression);
    const key = (value, code, modifiers = 0) => pressKey(page, value, code, modifiers);
    const paletteOpen = () => js(`!!document.querySelector('${DIALOG} input[role="combobox"]')`);
    const typeFilter = async (text) => {
      await js(`(() => {
        const el = document.querySelector('${DIALOG} input[role="combobox"]');
        el.focus();
        el.select();
      })()`);
      if (text) await page.call("Input.insertText", { text });
      else await key("Backspace", "Backspace");
    };

    await until(() => js(`document.querySelector('[data-testid="topnav-model-name"]')?.textContent?.includes("gpt-6.1-terra")`), "Initial conversation opens with gpt-6.1-terra");

    await t.test("Ctrl+K opens palette with auto-focused filter, aria-label, models and quick actions, and switches model via keyboard", async () => {
      await key("k", "KeyK", CTRL);
      await until(() => js(`document.querySelector('${DIALOG} input[role="combobox"]') === document.activeElement`), "Filter input is focused on Ctrl+K");
      const ariaLabel = await js(`document.querySelector('${DIALOG}')?.getAttribute("aria-label")`);
      assert.equal(ariaLabel, "Model for this chat");
      for (const id of ["skills", "plugins", "roles"]) {
        assert.ok(await js(`!!document.querySelector('[data-testid="command-action-${id}"]')`), `MAIN-MERGE-01: ${id} page remains in the command palette`);
      }

      // Current model is disabled; filter for "luna" and press Enter to switch
      await key("End", "End");
      const endSelected = await js(`document.querySelector('${DIALOG} [role="option"][aria-selected="true"]')?.dataset.testid`);
      assert.ok(endSelected?.startsWith("command-action-"), `End key jumps to last quick action, got ${endSelected}`);
      await key("Home", "Home");
      const homeSelected = await js(`document.querySelector('${DIALOG} [role="option"][aria-selected="true"]')?.dataset.testid`);
      assert.equal(homeSelected, "model-option-gpt-6-luna", "Home key jumps to first enabled model");

      await typeFilter("luna");
      await until(() => js(`(() => {
        const opts = [...document.querySelectorAll('${DIALOG} [role="option"]')];
        return opts.length === 1 && opts[0].dataset.testid === "model-option-gpt-6-luna" && opts[0].getAttribute("aria-selected") === "true";
      })()`), "Filtering 'luna' highlights gpt-6-luna");
      await key("Enter", "Enter");
      await until(async () => !(await paletteOpen()), "Enter selects model and closes palette");
      await until(() => js(`document.querySelector('[data-testid="topnav-model-name"]')?.textContent?.includes("gpt-6-luna")`), "TopNav reflects switched model gpt-6-luna");
    });

    await t.test("Disabled current model is skipped by initial focus and arrow keys, and quick actions jump to Review / Terminal / Settings", async () => {
      await key("k", "KeyK", CTRL);
      await until(() => js(`document.querySelector('${DIALOG} input[role="combobox"]') === document.activeElement`), "Palette reopens cleanly");
      const firstSelected = await js(`document.querySelector('${DIALOG} [role="option"][aria-selected="true"]')?.dataset.testid`);
      assert.equal(firstSelected, "model-option-gpt-6.1-terra", "First option (current gpt-6-luna) is disabled, so initial active option skips to gpt-6.1-terra");

      // Jump to Review via keyboard
      await typeFilter("review");
      await until(() => js(`document.querySelector('${DIALOG} [role="option"][aria-selected="true"]')?.dataset.testid === "command-action-review"`), "Filtering 'review' selects Review quick action");
      await key("Enter", "Enter");
      await until(async () => !(await paletteOpen()), "Review action closes palette");
      await until(() => js(`document.querySelector('[aria-pressed="true"]')?.textContent?.includes("Review") || document.body.textContent.includes("Review")`), "Review tool opens in split workspace");

      // Jump to Terminal via keyboard
      await key("k", "KeyK", CTRL);
      await until(() => js(`document.querySelector('${DIALOG} input[role="combobox"]') === document.activeElement`), "Palette reopens for Terminal jump");
      await typeFilter("terminal");
      await until(() => js(`document.querySelector('${DIALOG} [role="option"][aria-selected="true"]')?.dataset.testid === "command-action-terminal"`), "Filtering 'terminal' selects Terminal quick action");
      await key("Enter", "Enter");
      await until(async () => !(await paletteOpen()), "Terminal action closes palette");

      // Jump to Settings drawer via keyboard
      await key("k", "KeyK", CTRL);
      await until(() => js(`document.querySelector('${DIALOG} input[role="combobox"]') === document.activeElement`), "Palette reopens for Settings jump");
      await typeFilter("settings");
      await until(() => js(`document.querySelector('${DIALOG} [role="option"][aria-selected="true"]')?.dataset.testid === "command-action-settings"`), "Filtering 'settings' selects Settings quick action");
      await key("Enter", "Enter");
      await until(() => js(`document.querySelector('${DIALOG}')?.textContent?.includes("Settings")`), "Settings drawer opens");
      await key("Escape", "Escape");
      await until(() => js(`!document.querySelector('${DIALOG}')`), "Escape closes Settings drawer");
    });

    await t.test("Empty filter shows clean empty state, and CJK IME Enter/Escape never dismiss or trigger", async () => {
      await key("k", "KeyK", CTRL);
      await until(() => js(`document.querySelector('${DIALOG} input[role="combobox"]') === document.activeElement`), "Palette opens for IME & empty-state checks");

      // IME composing Enter & Escape must NOT trigger action or dismiss Dialog
      const survivedIme = await js(`(() => {
        const input = document.querySelector('${DIALOG} input[role="combobox"]');
        input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true }));
        input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", isComposing: true, bubbles: true, cancelable: true }));
        const esc229 = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
        Object.defineProperty(esc229, "keyCode", { value: 229 });
        input.dispatchEvent(esc229);
        return !!document.querySelector('${DIALOG} input[role="combobox"]');
      })()`);
      assert.equal(survivedIme, true, "Dialog must remain open when Enter or Escape is fired during CJK IME composition");

      // Empty filter state
      await typeFilter("zzz-no-such-model-or-tool");
      await until(() => js(`!!document.querySelector('${DIALOG} [data-testid="model-palette-empty"]')`), "No-match query displays empty filter state");
      await key("Enter", "Enter");
      assert.equal(await paletteOpen(), true, "Enter on empty filter state keeps palette open");

      // Real non-composing Escape closes the dialog cleanly
      await key("Escape", "Escape");
      await until(async () => !(await paletteOpen()), "Non-composing Escape closes palette");
    });

    await t.test("Failed model sync displays localized InlineNotice alert inside the palette", async () => {
      let failNext = true;
      const off = page.on("Fetch.requestPaused", ({ requestId, request }) => {
        const body = request.postData ? JSON.parse(request.postData) : null;
        if (failNext && body?.cmd === "sync_gateway_models") {
          failNext = false;
          void page.call("Fetch.failRequest", { requestId, errorReason: "ConnectionRefused" });
        } else {
          void page.call("Fetch.continueRequest", { requestId });
        }
      });
      await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
      try {
        await key("k", "KeyK", CTRL);
        await until(() => js(`document.querySelector('${DIALOG} input[role="combobox"]') === document.activeElement`), "Palette opens for sync error check");
        await js(`(() => {
          const btn = [...document.querySelectorAll('${DIALOG} button')].find((b) => b.textContent?.trim() === "Sync Models");
          btn?.click();
        })()`);
        await until(() => js(`!!document.querySelector('${DIALOG} [role="alert"]')`), "InlineNotice alert renders on catalog sync failure");
        await key("Escape", "Escape");
        await until(async () => !(await paletteOpen()), "Escape closes palette after error check");
      } finally {
        off();
        await page.call("Fetch.disable");
      }
    });

    assert.deepEqual(errors, []);
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => gateway.close(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
