// 职责：验证受管本地工作区按需创建、Collaborate 写审批拒绝零残留，以及 pi 原生 write/read/bash 工具在受管目录中的执行（W1）。
// 边界与依赖：归属 `bench/scenarios`，仅通过真实 HTTP/SSE shell 与临时目录回环网关黑盒验证。
// 核心不变量/约束：纯聊天与被拒写调用绝不创建 Documents 目录；创建受管工作区后发出 `conversation:workspace_created` 且不同会话工作区严格隔离。
import assert from "node:assert/strict";
import { mkdir, readFile, readdir, realpath } from "node:fs/promises";
import path from "node:path";
import { newConversation, runTracked, startGroup } from "../lib/group.mjs";
import { APPROVE_ONCE, DENY, toolTurn } from "../lib/tools.mjs";

export async function runManagedWorkspaces(ctx) {
  const documents = path.join(ctx.tmpRoot, "workspace-documents");
  await mkdir(documents);
  const g = await startGroup(ctx, "managed-workspaces", { extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } });
  try {
    const conv = await newConversation(g, "Model workspace");
    const args = { conversationId: conv.id };
    await g.client.command("set_conversation_permission", { ...args, mode: "collaborate" });
    g.gateway.on("W_CHAT", () => ({ chunks: ["A plain chat reply."] }));
    const chat = await runTracked(g, { tag: "W_CHAT", conversationId: conv.id });
    assert.equal(chat.storedContent, "A plain chat reply.");
    assert.deepEqual(await readdir(documents), []);
    assert.ok(chat.upstream[0]?.toolNames.includes("write"), "Unbound chats must advertise pi write tool");
    const calls = [{ name: "write", args: { path: "note.txt", content: "Model wrote this text." } }];
    const denied = await toolTurn(g, conv.id, "W_DENY", calls, { onApproval: DENY });
    assert.equal(denied.approvals.length, 1);
    assert.deepEqual(await readdir(documents), []);

    await g.client.command("create_workspace", { conversationId: conv.id, name: null });
    const status = await g.client.command("get_workspace_status", args);
    assert.equal(status.isGitRepo, false);
    assert.equal(status.worktreePath ?? null, null);
    const created = g.client.events.filter((ev) => ev.event === "conversation:workspace_created" && ev.payload.conversationId === conv.id);
    assert.deepEqual(created.map((event) => event.payload.workspaceRoot), [status.rootPath]);
    assert.ok(path.relative(await realpath(documents), status.rootPath).startsWith("noexp" + path.sep));

    const accepted = await toolTurn(g, conv.id, "W_WRITE", calls, { onApproval: APPROVE_ONCE });
    assert.equal(accepted.approvals.length, 1);
    assert.equal(await readFile(path.join(status.rootPath, "note.txt"), "utf8"), calls[0].args.content);
    const read = await toolTurn(g, conv.id, "W_READ", [{ name: "read", args: { path: "note.txt" } }]);
    assert.ok(String(read.results[0]?.raw ?? "").includes(calls[0].args.content));

    const terminal = await newConversation(g, "First terminal");
    await g.client.command("create_workspace", { conversationId: terminal.id, name: null });
    await g.client.command("set_conversation_permission", { conversationId: terminal.id, mode: "plan" });
    const command = process.platform === "win32" ? "cd" : "pwd";
    const executed = await toolTurn(g, terminal.id, "W_TERM", [{ name: "bash", args: { command } }], { onApproval: APPROVE_ONCE });
    const terminalStatus = await g.client.command("get_workspace_status", { conversationId: terminal.id });
    const actualCwd = await realpath(String(executed.results[0]?.raw ?? "").trim());
    assert.equal(actualCwd, await realpath(terminalStatus.rootPath));
    assert.notEqual(actualCwd, await realpath(status.rootPath));
    ctx.card.check("W1", "Local model tools provision a single workspace after approval", "must",
      "plain chat and denied write create no directory; approved write, read and terminal use persisted folders", true,
      "Observed Responses requests, Ask decisions, file bytes, command exit and workspace event");
  } catch (error) {
    ctx.card.check("W1", "Local model tools provision a single workspace after approval", "must",
      "plain chat, denied write, approved file read/write and terminal", false, error.message);
  } finally {
    await g.stop();
  }
}
