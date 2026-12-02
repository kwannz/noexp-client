import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

const NOTICE = "[data-testid=worktree-cleanup-notice]";

function git(cwd, ...args) {
  return execFileSync("git", ["-c", "user.name=test", "-c", "user.email=test@noexp.local", ...args], { cwd, encoding: "utf8" });
}

// INFRA-07b: a leftover sub-run worktree the startup cleanup could not remove (here a locked one,
// which `git worktree remove --force` refuses and whose branch `git branch -D` keeps) used to be
// reported only in the log. The app now tells the user which one is left and how to remove it.
test("[INFRA-07b] startup worktree cleanup failures are shown in the app until dismissed, reported again at each start while the leftover remains, and gone once it is cleaned", { timeout: 180_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-wt-cleanup-"));
  let server, browser, bodyError;
  try {
    const repo = path.join(dir, "repo");
    await mkdir(repo);
    git(repo, "init", "-q");
    await writeFile(path.join(repo, "a.txt"), "a\n");
    git(repo, "add", "-A");
    git(repo, "commit", "-q", "-m", "initial");
    const dataDir = path.join(dir, "appdata");
    const leftover = path.join(dataDir, "worktrees", "locked-leftover");
    await mkdir(path.dirname(leftover), { recursive: true });
    git(repo, "worktree", "add", "-q", "-b", "noexp/locked-leftover", "--", leftover);
    git(repo, "worktree", "lock", "--", leftover);

    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    const binary = serverBinary().path;
    server = await startServer({ binary, distDir, dataDir });
    assert.match(git(repo, "worktree", "list", "--porcelain"), /locked-leftover/, "precondition: the cleanup really left the worktree registered");
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl });

    const notice = await until(() => page.evaluate(`document.querySelector(${JSON.stringify(NOTICE)})?.innerText ?? null`),
      "a failed startup worktree cleanup must be shown in the app");
    assert.match(notice, /1 temporary Git worktree/);
    assert.ok(notice.includes("locked-leftover"), notice);
    // The hint's git branch -D <branch> and the repository to run it in are shown for the leftover.
    assert.ok(notice.includes("Branch: noexp/locked-leftover"), notice);
    assert.ok(notice.includes(`Repository: `) && notice.includes(path.join(path.basename(dir), "repo")), notice);
    // Each failed step is named in the user's language, not by the cleanup's internal step id.
    assert.ok(notice.includes("Git could not remove the worktree:"), notice);
    assert.ok(notice.includes("Git could not delete the worktree's branch:"), notice);
    for (const internal of ["worktree remove:", "branch delete:", "directory remove:"]) {
      assert.ok(!notice.includes(internal), `internal step id ${internal} shown: ${notice}`);
    }
    assert.match(notice, /git worktree unlock/, "the notice says how to remove the leftover");

    await page.evaluate(`[...document.querySelectorAll(${JSON.stringify(NOTICE + " button")})].find((b) => b.textContent.trim() === "Close").click()`);
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(NOTICE)}) === null`), "Close must dismiss the notice");

    const listFailures = () => page.evaluate(`(async () => {
      const { csrfToken } = await (await fetch("/api/auth/session")).json();
      const r = await fetch("/api/command", { method: "POST", headers: { "content-type": "application/json", "x-noexp-csrf": csrfToken },
        body: JSON.stringify({ cmd: "list_startup_cleanup_failures" }) });
      return [r.status, await r.json()];
    })()`);
    const restart = async () => {
      await server.stop();
      server = await startServer({ binary, distDir, dataDir });
      await page.call("Page.navigate", { url: server.baseUrl });
      await until(() => page.evaluate(`[...document.querySelectorAll("button")].some((b) => /New Chat/i.test(b.textContent))`), "the app must load");
    };

    // INFRA-07c: the registration and the branch are still in the repository, so a restart reports
    // the leftover again (it used to delete the directory at the first start and then say nothing).
    await restart();
    assert.match(git(repo, "worktree", "list", "--porcelain"), /locked-leftover/, "precondition: still registered");
    const again = await until(() => page.evaluate(`document.querySelector(${JSON.stringify(NOTICE)})?.innerText ?? null`),
      "a leftover still registered in Git must be reported again after a restart");
    assert.ok(again.includes("locked-leftover") && again.includes("Branch: noexp/locked-leftover"), again);
    assert.ok(!again.includes("will not list this leftover again"), again);
    const [status, failures] = await listFailures();
    assert.equal(status, 200);
    assert.deepEqual(failures.map((f) => [f.step, f.checkedAgainAtNextStart]), [["worktreeRemove", true], ["branchDelete", true]]);

    // After the user unlocks it, the next start removes the worktree and its branch and reports nothing.
    git(repo, "worktree", "unlock", "--", leftover);
    await restart();
    assert.deepEqual(await listFailures(), [200, []], "a start that cleaned everything reports no failures");
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(NOTICE)}) === null`), true);
    assert.doesNotMatch(git(repo, "worktree", "list", "--porcelain"), /locked-leftover/);
    assert.equal(git(repo, "branch", "--list", "noexp/locked-leftover").trim(), "");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
