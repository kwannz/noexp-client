// 职责：经真实 HTTP 命令执行 Git 逐块审阅并核验工作区及索引。
// 边界与依赖：只写临时仓库，复用原有 Git 与服务夹具。
// 核心不变量：只接受或拒绝选中块，已接受块和其他文件逐字保持。
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { withApp } from "../../app-eval/fixture.mjs";
import { makeWorkspace, bindWorkspace, git } from "../../lib/tools.mjs";
import { record } from "./execution.mjs";
export async function reviewHunks(ctx, reject) {
  return withApp(ctx.id, async app => {
    const before = Array.from({ length: 40 }, (_, i) => `line ${i}\n`).join("");
    const first = before.replace("line 2\n", "accepted first\n");
    const after = first.replace("line 35\n", "second edit\n");
    const root = makeWorkspace(app.tmpRoot, "review", { "file.txt": before, "other.txt": "untouched\n" });
    const chat = await app.client.command("create_conversation", { title: ctx.id });
    await bindWorkspace(app, chat.id, root, "collaborate");
    await writeFile(path.join(root, "file.txt"), after);
    const diff = await app.client.command("get_structured_diff", { conversationId: chat.id, scope: "conversation", checkpointId: null });
    assert.equal(diff.files.length, 1); assert.equal(diff.files[0].hunks.length, 2);
    const select = (hunk, decision) => app.client.command("review_hunk", { conversationId: chat.id, scope: "conversation", checkpointId: null, filePath: "file.txt", hunk, decision });
    await select(diff.files[0].hunks[0], "accept");
    assert.equal(git(root, "show", ":file.txt"), first);
    assert.equal(await readFile(path.join(root, "file.txt"), "utf8"), after);
    const index = await readFile(path.join(root, ".git/index"));
    await select(diff.files[0].hunks[1], reject ? "reject" : "accept");
    assert.equal(await readFile(path.join(root, "file.txt"), "utf8"), reject ? first : after);
    assert.equal(git(root, "show", ":file.txt"), reject ? first : after);
    if (reject) assert.deepEqual(await readFile(path.join(root, ".git/index")), index);
    assert.equal(await readFile(path.join(root, "other.txt"), "utf8"), "untouched\n");
    return record(ctx, { hunks: diff.files[0].hunks, decision: reject ? "reject" : "accept", staged: git(root, "show", ":file.txt") }, { hunks: 2 });
  });
}
