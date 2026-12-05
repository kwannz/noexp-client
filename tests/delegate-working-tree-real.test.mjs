// 职责：验证真实子代理完成后合入未提交编辑，失败后丢弃隔离编辑。
// 边界与依赖：真实 pi、Git 和 SQLite，仅外部模型由 HTTP 协议对端替代。
// 核心不变量：成功的子代理写入不能在回收工作树时丢失，父目录未提交文件保持原样。
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { startGroup, newConversation } from "../bench/lib/group.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("APP-QA-DELEGATE-PROTOCOL-01 completed edits merge and rejected edits stay isolated before cleanup", { timeout: 120000 }, async (t) => {
  const tmpRoot = await mkdtemp(path.join(os.tmpdir(), "noexp-delegate-working-tree-"));
  deferCleanup(t, () => rm(tmpRoot, { recursive: true, force: true }));
  await writeFile(path.join(tmpRoot, "index.html"), "<!doctype html><title>delegate acceptance</title>");
  const group = await startGroup({ tmpRoot, distDir: tmpRoot, binary: serverBinary().path }, "delegate");
  deferCleanup(t, () => group.stop());
  group.gateway.state.captureText = true;
  const root = makeWorkspace(tmpRoot, "repo", { "accepted.txt": "original\n", "rejected.txt": "original\n", "parent.txt": "original parent\n" });
  await writeFile(path.join(root, "parent.txt"), "PARENT_UNCOMMITTED\n");
  const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
  const initialBranches = git("branch", "--format=%(refname)");
  for (const accept of [true, false]) {
    const file = accept ? "accepted.txt" : "rejected.txt";
    const tag = accept ? "delegate-accepted" : "delegate-rejected";
    const content = accept ? "ACCEPTED_CHILD_EDIT\n" : "REJECTED_CHILD_EDIT\n";
    group.gateway.on(tag, (request) => {
      if (request.lastUserText.startsWith("Evaluate whether the worker output")) {
        const observed = request.toolMessages.find((message) => message.id === `verify-${tag}`);
        if (!observed) return { chunks: [], toolCalls: [{ id: `verify-${tag}`, name: "read", arguments: JSON.stringify({ path: file }) }] };
        assert.ok(observed.content.includes(content.trim()), "verifier reads the actual isolated file");
        return { chunks: [JSON.stringify({ passed: accept, criteria: [{ text: "persist the edit", result: accept ? "met" : "not_met", checked: file }], rework: accept ? "" : "Do not accept this edit." })] };
      }
      if (!request.toolMessages.some((message) => message.id === `write-${tag}`)) return {
        chunks: [],
        toolCalls: [{ id: `write-${tag}`, name: "write", arguments: JSON.stringify({ path: file, content }) }],
      };
      return { chunks: [JSON.stringify({ status: "completed", summary: "Updated the requested file.", evidence: [file] })] };
    });
    const chat = await newConversation(group, tag);
    await bindWorkspace(group, chat.id, root, "yolo");
    const turn = await toolTurn(group, chat.id, `parent-${tag}`, [{ name: "delegate", args: {
      task: `[[@${tag}]] Edit ${file} and report it.`, role: "software_engineer", acceptance_criteria: "persist the edit",
    } }], { onApproval: APPROVE_ONCE, timeoutMs: 60000 });
    assert.equal(turn.results[0].json.verified, accept, JSON.stringify({ result: turn.results[0], requests: group.gateway.byTag(tag).map((request) => ({ user: request.lastUserText.slice(0, 120), tools: request.toolMessages })) }));
    assert.equal(turn.results[0].json.status, accept ? "completed" : "incomplete");
    assert.equal(await readFile(path.join(root, file), "utf8"), accept ? content : "original\n", "completed child writes must survive cleanup");
    assert.equal(await readFile(path.join(root, "parent.txt"), "utf8"), "PARENT_UNCOMMITTED\n");
    assert.equal(git("diff", "--cached"), "", "parent index is not populated by the child's automatic commit");
    assert.equal(git("branch", "--format=%(refname)"), initialBranches, "no delegated branches remain");
    assert.equal(git("worktree", "list", "--porcelain").split("worktree ").length - 1, 1, "no delegated worktrees remain");
  }
});
