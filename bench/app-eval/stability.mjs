// 职责：连续真实对话与工作区切换，记录 RSS 趋势及 Git 资源清理。
// 边界与依赖：真实 pi、Git、SQLite、生产浏览器；外部模型通过 HTTP 协议对端。
// 核心不变量：二十回合确实 Done 且落盘，十个工作区切换不遗留额外分支或工作树。
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { performance } from "node:perf_hooks";
import { makeWorkspace, bindWorkspace } from "../lib/tools.mjs";
import { selectHistoryItem } from "../../tests/helpers/chromium.mjs";
import { withApp, navigate, typeText, composer, pressKey, until, screenshot } from "./fixture.mjs";
import { exercisePty } from "./terminal.mjs";

export async function stability({ terminalRounds = 0 } = {}) {
  return withApp("stability", async (app) => {
    const chats = [], roots = [], rss = [], turns = [];
    for (let i = 0; i < 10; i++) {
      const root = makeWorkspace(app.tmpRoot, `workspace-${i}`, { "README.md": `workspace ${i}\n` });
      const chat = await app.client.command("create_conversation", { title: `Stability workspace ${i}` });
      await bindWorkspace(app, chat.id, root, "yolo");
      chats.push(chat); roots.push(root);
    }
    await navigate(app);
    const select = async (chat) => {
      await app.page.evaluate(`[...document.querySelectorAll('aside span')].find(e => !e.childElementCount && e.textContent.trim() === ${JSON.stringify(chat.title)})?.scrollIntoView({block:'center'})`);
      await selectHistoryItem(app.page, chat.title);
      await until(() => app.page.evaluate(`!!document.querySelector(${JSON.stringify(composer)})`), "selected conversation is loaded");
    };
    await select(chats[0]);
    rss.push({ step: "before", kb: app.server.rssKb() });
    for (let i = 0; i < 20; i++) {
      const tag = `stability-${i}`;
      app.gateway.on(tag, () => ({ chunks: [`completed-round-${i}`] }));
      const start = performance.now(), before = app.client.events.length;
      await typeText(app.page, composer, `[[@${tag}]] Round ${i}`);
      await pressKey(app.page, "Enter", "Enter");
      const started = await until(() => app.client.events.slice(before).find((event) => event.event === "run:phase" && event.payload.conversationId === chats[0].id), "actual browser prompt starts run");
      const terminal = await app.client.waitFor((event) => event.payload?.runId === started.payload.runId && ["run:done", "run:error"].includes(event.event), 30000);
      assert.ok(terminal, "each round terminates");
      assert.equal(terminal.event, "run:done", JSON.stringify(terminal));
      const tree = await app.client.command("get_conversation_tree", { conversationId: chats[0].id });
      assert.ok(tree.activePath.some((message) => message.content.includes(`completed-round-${i}`)), "terminal follows durable output");
      await until(() => app.page.evaluate(`document.querySelector(${JSON.stringify(composer)})?.value === '' && !document.querySelector(${JSON.stringify(composer)})?.disabled`), "composer ready for next turn");
      rss.push({ step: `turn-${i + 1}`, kb: app.server.rssKb() });
      turns.push({ index: i + 1, outcome: "done", milliseconds: performance.now() - start });
    }
    const switches = [];
    for (const chat of chats) {
      const start = performance.now();
      await select(chat);
      const workspace = await app.client.command("get_workspace_status", { conversationId: chat.id });
      assert.ok(workspace.rootPath && workspace.isGitRepo);
      switches.push({ title: chat.title, milliseconds: performance.now() - start });
    }
    for (const root of roots) {
      const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
      assert.equal(git("worktree", "list", "--porcelain").split("\n").filter((line) => line.startsWith("worktree ")).length, 1);
      assert.equal(git("branch", "--format=%(refname)").split("\n").length, 1);
      assert.equal(git("status", "--porcelain"), "");
    }
    rss.push({ step: "after-switches", kb: app.server.rssKb() });
    const terminals = [];
    if (terminalRounds > 0) {
      await bindWorkspace(app, chats[0].id, roots[0], "collaborate");
      await select(chats[0]);
      terminals.push(...await exercisePty(app, chats[0], terminalRounds, () => rss.push({ step: `pty-${rss.length}`, kb: app.server.rssKb() })));
      assert.deepEqual(await app.client.command("list_terminal_sessions"), []);
      rss.push({ step: "after-terminals", kb: app.server.rssKb() });
    }
    assert.ok(rss.every((sample) => Number.isFinite(sample.kb) && sample.kb > 0), "RSS must be measured");
    await screenshot(app.page, "stability-after-twenty-turns-ten-workspaces");
    return { turns, switches, terminals, rss, rssDeltaKb: rss.at(-1).kb - rss[0].kb, extraWorktrees: 0, extraBranches: 0 };
  });
}
