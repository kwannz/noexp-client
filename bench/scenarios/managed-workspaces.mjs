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
    assert.ok(chat.upstream[0]?.toolNames.includes("workspace_write_file"), "Unbound chats must advertise local tools");
    const calls = [{ name: "workspace_write_file", args: { path: "note.txt", content: "Model wrote this text." } }];
    const denied = await toolTurn(g, conv.id, "W_DENY", calls, { onApproval: DENY });
    assert.equal(denied.approvals.length, 1);
    assert.deepEqual(await readdir(documents), []);

    const accepted = await toolTurn(g, conv.id, "W_WRITE", calls, { onApproval: APPROVE_ONCE });
    assert.equal(accepted.approvals.length, 1);
    assert.equal(accepted.results[0]?.json?.path, "note.txt");
    const status = await g.client.command("get_workspace_status", args);
    assert.equal(status.isGitRepo, false);
    assert.equal(status.worktreePath ?? null, null);
    const created = g.client.events.filter((ev) => ev.event === "conversation:workspace_created" && ev.payload.conversationId === conv.id);
    assert.deepEqual(created.map((event) => event.payload.workspaceRoot), [status.rootPath]);
    // The server resolves the Documents location through symlinks (macOS os.tmpdir() is /var -> /private/var).
    assert.ok(path.relative(await realpath(documents), status.rootPath).startsWith("noexp" + path.sep));
    assert.equal(await readFile(path.join(status.rootPath, "note.txt"), "utf8"), calls[0].args.content);
    const read = await toolTurn(g, conv.id, "W_READ", [{ name: "workspace_read_file", args: { path: "note.txt" } }]);
    assert.equal(read.results[0]?.json?.content, calls[0].args.content);
    const terminal = await newConversation(g, "First terminal");
    await g.client.command("set_conversation_permission", { conversationId: terminal.id, mode: "plan" });
    const command = process.platform === "win32" ? "dir" : "pwd";
    const executed = await toolTurn(g, terminal.id, "W_TERM", [{ name: "workspace_terminal_exec", args: { command } }], { onApproval: APPROVE_ONCE });
    const actual = executed.results[0]?.json;
    assert.equal(actual?.exitCode, 0);
    const terminalStatus = await g.client.command("get_workspace_status", { conversationId: terminal.id });
    assert.equal(actual.cwd, terminalStatus.rootPath);
    assert.notEqual(actual.cwd, status.rootPath);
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
