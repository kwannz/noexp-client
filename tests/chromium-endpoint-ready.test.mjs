import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

for (const [state, content] of [["empty", ""], ["truncated", "1\n/devtools/browser/a"]]) {
  test(`[NC-CL-10-BROWSER-04] ${state} debugging endpoint content does not signal ready real Chromium`, { timeout: 30_000 }, async (t) => {
    const binary = chromiumExecutable();
    if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
    const dir = await mkdtemp(path.join(tmpdir(), "noexp-chromium-endpoint-"));
    let browser, bodyError;
    try {
      // Chrome creates then writes this file. Retain an incomplete state before starting
      // the real process; Chrome itself must publish the usable endpoint, not a test responder.
      await writeFile(path.join(dir, "DevToolsActivePort"), content);
      browser = await startTestChromium(binary, dir, [], { isolated: true });
      const page = await browser.open("about:blank");
      assert.equal(await page.evaluate("2 + 3"), 5);
    } catch (error) {
      bodyError = error;
    } finally {
      await cleanupResources([
        () => browser?.stop(),
        () => rm(dir, { recursive: true, force: true }),
      ], bodyError);
    }
  });
}
