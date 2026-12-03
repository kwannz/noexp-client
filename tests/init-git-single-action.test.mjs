import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const HARNESS_DIR = scratchDir("ws01-init-git");

/**
 * The review panel and the file panel each get "Initialize Git" from the app as a prop. Both are
 * wired to the one workspace-store action, exactly as SplitWorkspace wires them.
 */
async function buildHarness(distDir) {
  await mkdir(HARNESS_DIR, { recursive: true });
  const entry = path.join(HARNESS_DIR, "init-git-entry.tsx");
  await writeFile(entry, `
import React from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { ReviewPane } from "@/features/review/ReviewPane";
import { FilesPane } from "@/features/files/FilesPane";
import { useWorkspaceStore, useWorkspaceSnapshot } from "@/features/workspace/store";
import { initWorkspaceGit } from "@/app/workspaceGit";

const w = window as unknown as Record<string, unknown> & { calls: string[]; mutated: number };
w.calls = [];
w.mutated = 0;
const onInitGit = (conversationId: string) => {
  w.calls.push(conversationId);
  return initWorkspaceGit(conversationId);
};
function Files({ id, cwd }: { id: string; cwd: string }) {
  const { status } = useWorkspaceSnapshot(id);
  return (
    <FilesPane conversationId={id} cwd={cwd} isGitRepo={status?.isGitRepo ?? false} permissionMode="collaborate"
      visible onOpenFolder={() => {}} onInitGit={onInitGit} onWorkspaceChanged={() => { w.mutated += 1; }} />
  );
}
w.ipc = ipc;
w.workspace = useWorkspaceStore;
w.mount = (review: { id: string; cwd: string }, files: { id: string; cwd: string }) => {
  createRoot(document.getElementById("root")!).render(
    <I18nProvider initialLocale="en">
      <section id="review">
        <ReviewPane visible conversationId={review.id} workspaceCwd={review.cwd} onSendAnnotations={() => {}}
          onInitGit={onInitGit} onWorkspaceMutated={() => { w.mutated += 1; }} />
      </section>
      <section id="files"><Files id={files.id} cwd={files.cwd} /></section>
    </I18nProvider>,
  );
};
`);
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: distDir,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ["iife"], name: "InitGitHarness", fileName: () => "harness.js" },
    },
  });
  await writeFile(path.join(distDir, "index.html"),
    `<!doctype html><body><div id="root"></div><script src="/harness.js"></script></body>`);
}

test("[WS-01] the review and file panels both initialize Git through the one workspace action and refresh", { timeout: 120_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-ws01-init-git-"));
  let server, browser;
  let bodyError;
  try {
    const reviewed = path.join(dir, "reviewed");
    const filed = path.join(dir, "filed");
    const distDir = path.join(dir, "dist");
    await mkdir(reviewed); await mkdir(filed); await mkdir(distDir);
    await writeFile(path.join(reviewed, "notes.txt"), "plain\n");
    await writeFile(path.join(filed, "notes.txt"), "plain\n");
    await buildHarness(distDir);
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(server.baseUrl);
    const until = async (expr, message) => {
      const by = Date.now() + 10_000;
      for (;;) {
        const value = await page.evaluate(expr).catch(() => null);
        if (value) return value;
        assert.ok(Date.now() < by, message);
        await delay(50);
      }
    };
    await until("typeof window.mount === 'function'", "the harness loads");
    // ADR-011: the first session request issues the cookie without any code.
    assert.equal(await page.evaluate("fetch('/api/auth/session').then(r => r.status)"), 200);

    const ids = await page.evaluate(`(async () => {
      const review = await window.ipc.createConversation({ title: "Review plain" });
      await window.ipc.bindWorkspace(review.id, ${JSON.stringify(reviewed)});
      const files = await window.ipc.createConversation({ title: "Files plain" });
      await window.ipc.bindWorkspace(files.id, ${JSON.stringify(filed)});
      await window.workspace.getState().refreshStatus(files.id);
      window.mount({ id: review.id, cwd: ${JSON.stringify(reviewed)} }, { id: files.id, cwd: ${JSON.stringify(filed)} });
      return { review: review.id, files: files.id };
    })()`);

    await until(`!!document.querySelector('#review [data-testid="review-init-git"]')`, "review offers Git in a plain folder");
    await page.evaluate(`document.querySelector('#review [data-testid="review-init-git"]').click()`);
    await until(`!document.querySelector('#review [data-testid="review-init-git"]') && window.mutated === 1`,
      "review reloads against the new repository after Initialize Git");
    assert.ok((await stat(path.join(reviewed, ".git"))).isDirectory(), "Git really initialized the reviewed folder");
    assert.equal(await page.evaluate(`window.workspace.getState().byConversation[${JSON.stringify(ids.review)}].status.isGitRepo`), true,
      "the workspace status the bar reads was refreshed by the same action");

    await until(`!!document.querySelector('#files [data-testid="files-init-git"]:not([disabled])')`, "files offers Git in a plain folder");
    await page.evaluate(`document.querySelector('#files [data-testid="files-init-git"]').click()`);
    await until(`!document.querySelector('#files [data-testid="files-init-git"]') && window.mutated === 2`,
      "the file panel follows the refreshed workspace status");
    assert.ok((await stat(path.join(filed, ".git"))).isDirectory(), "Git really initialized the second folder");

    assert.deepEqual(await page.evaluate("window.calls"), [ids.review, ids.files], "both panels used the one action");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.isRunning() ? server.stop() : undefined,
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
