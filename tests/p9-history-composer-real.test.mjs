/**
 * 职责：在真实应用中验证撤销/重做命令、历史刷新与逐块审阅。
 * 边界与依赖：使用真实 SQLite、Git、pi 和隔离 Chromium；仅模型网关使用协议对端。
 * 核心不变量：历史命令不发送给模型，成功才清草稿，逐块操作不影响其他块。
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("[P9-HISTORY-UI] real composer restores Git and history; real review accepts and rejects separate hunks across files", { timeout: 180_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("No isolated Chromium available");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-history-ui-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const gateway = await createGateway();
  let server, client, browser;
  deferCleanup(t, async () => { await browser?.stop(); client?.close(); await server?.stop(); await gateway.close(); });
  server = await startServer({ binary: serverBinary().path, distDir: await ensureTestDistDir(path.join(dir, "dist")), dataDir: path.join(dir, "data"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  const before = Array.from({ length: 64 }, (_, i) => `line ${i + 1}\n`).join("");
  const after = before.replace("line 3\n", "first change\n").replace("line 55\n", "second change\n");
  const otherBefore = "other original\n", otherAfter = "other changed\n";
  const root = makeWorkspace(dir, "repo", { "notes.txt": before, "z-other.txt": otherBefore });
  let chat = await client.command("create_conversation", { title: "History UI acceptance", activeModel: BENCH_MODEL });
  await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: root });
  await client.command("create_git_worktree", { conversationId: chat.id, branchName: "history-ui" });
  chat = await client.command("set_conversation_permission", { conversationId: chat.id, mode: "yolo" });
  const file = path.join(chat.worktreePath, "notes.txt");
  const otherFile = path.join(chat.worktreePath, "z-other.txt");
  gateway.on("history-ui", (_req, seq) => seq === 0
    ? { toolCalls: [{ id: "history_write", name: "write", arguments: JSON.stringify({ path: "notes.txt", content: after }) }, { id: "history_write_other", name: "write", arguments: JSON.stringify({ path: "z-other.txt", content: otherAfter }) }] }
    : { chunks: ["Both changes are ready to review."] });
  const sent = await client.command("send_message", { req: { conversationId: chat.id, parentId: null, content: "[[@history-ui]] Update both sections.", model: null, skillId: null, attachments: [], enableThinking: false, enableBrowser: false } });
  assert.ok(await client.waitTerminal(sent.runId, 60_000));
  assert.equal(await readFile(file, "utf8"), after);
  assert.equal(await readFile(otherFile, "utf8"), otherAfter);
  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  await page.call("Runtime.enable"); await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  await selectHistoryItem(page, chat.title);
  const js = (source) => page.evaluate(source);
  const command = async (text) => {
    await until(() => js('!!document.querySelector(".workspace-composer textarea")'), "selected conversation composer is ready");
    await js('document.querySelector(".workspace-composer textarea").focus()');
    await page.call("Input.insertText", { text });
    await pressKey(page, "Escape", "Escape");
    await pressKey(page, "Enter", "Enter");
  };
  await until(() => js('!!document.querySelector(".workspace-composer textarea")'), "composer loaded");
  await command("/undo");
  await until(async () => (await client.command("get_conversation_tree", { conversationId: chat.id })).activePath.length === 0, "undo removes the visible turn");
  assert.equal(await readFile(file, "utf8"), before);
  assert.equal(await readFile(otherFile, "utf8"), otherBefore);
  await until(() => js('document.querySelector(".workspace-composer textarea").value === ""'), "successful undo clears command");
  await command("/redo");
  await until(() => js('document.querySelector(".workspace-composer textarea").value === ""'), "successful redo clears command after history refresh");
  assert.equal(await readFile(file, "utf8"), after, "redo restores workspace content");
  assert.equal(await readFile(otherFile, "utf8"), otherAfter);
  const restored = await client.command("get_conversation_tree", { conversationId: chat.id });
  assert.ok(restored.activePath.some((item) => item.content.includes("Both changes are ready")));
  assert.ok(restored.activePath.every((item) => !["/undo", "/redo"].includes(item.content)), "control commands never enter model history");

  await clickElement(page, 'header button[aria-label="Toggle right workspace"]');
  await until(() => js('!!document.querySelector(".workspace-tool-tabs")'), "workspace opens");
  await js('[...document.querySelectorAll(".workspace-tool-tabs button")].find((b) => b.textContent.trim() === "Review").click()');
  await until(() => js('!!document.querySelector("[data-testid=review-accept-hunk-0]")'), "real diff hunks appear");
  await clickElement(page, '[data-testid=review-accept-hunk-0]');
  await until(() => execFileSync("git", ["diff", "--cached", "--", "notes.txt"], { cwd: chat.worktreePath, encoding: "utf8" }).includes("first change"), "accept stages one actual hunk");
  assert.ok(!execFileSync("git", ["diff", "--cached", "--", "notes.txt"], { cwd: chat.worktreePath, encoding: "utf8" }).includes("second change"));
  await clickElement(page, '[data-testid=review-reject-hunk-1]');
  await until(async () => (await readFile(file, "utf8")) === before.replace("line 3\n", "first change\n"), "reject restores only the other hunk");

  assert.equal(await readFile(otherFile, "utf8"), otherAfter, "reviewing notes does not change another file");
  assert.equal(execFileSync("git", ["show", ":notes.txt"], { cwd: chat.worktreePath, encoding: "utf8" }), before.replace("line 3\n", "first change\n"), "index contains exactly the accepted hunk");
  assert.equal(execFileSync("git", ["show", ":z-other.txt"], { cwd: chat.worktreePath, encoding: "utf8" }), otherBefore, "other file remains unstaged");
  const gitDir = execFileSync("git", ["rev-parse", "--absolute-git-dir"], { cwd: chat.worktreePath, encoding: "utf8" }).trim();
  const reviewIndex = await readFile(path.join(gitDir, "index"));
  await command("/undo");
  await until(() => js('document.querySelector(".workspace-composer textarea").value === ""'), "undo after selective review completes");
  assert.deepEqual(await readFile(path.join(gitDir, "index")), reviewIndex, "undo preserves the user index bytes");
  assert.equal(await readFile(file, "utf8"), before);
  assert.equal(await readFile(otherFile, "utf8"), otherBefore);
  await command("/redo");
  await until(() => js('document.querySelector(".workspace-composer textarea").value === ""'), "redo after selective review completes");
  assert.equal(await readFile(file, "utf8"), before.replace("line 3\n", "first change\n"));
  assert.equal(await readFile(otherFile, "utf8"), otherAfter);
  assert.deepEqual(await readFile(path.join(gitDir, "index")), reviewIndex, "redo preserves the user index bytes");

  const empty = await client.command("create_conversation", { title: "Empty undo", activeModel: BENCH_MODEL });
  await client.command("bind_workspace", { conversationId: empty.id, workspaceRoot: root });
  await page.call("Page.reload");
  await selectHistoryItem(page, "Empty undo");
  await command("/undo");
  await until(() => js('!!document.querySelector("[role=alert]")'), "empty undo reports an error");
  assert.equal(await js('document.querySelector(".workspace-composer textarea").value'), "/undo", "failed control command remains editable");
});
