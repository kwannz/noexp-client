// 职责：通过真实工作区提及命令验证目录、Git 与祖先规则上下文。
// 边界与依赖：临时 Git 和文件，复用统一工作区绑定及真实应用夹具。
// 核心不变量：内容从磁盘读取；超预算规则明确拒绝，不截断后冒充完整。
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { withApp } from "../../app-eval/fixture.mjs";
import { makeWorkspace, bindWorkspace, git } from "../../lib/tools.mjs";
import { record } from "./execution.mjs";

export async function contextProbe(ctx, kind) {
  return withApp(ctx.id, async app => {
    const root = makeWorkspace(app.tmpRoot, "context", {
      "src/nested/main.rs": "fn scenario_context() {}\n", "src/AGENTS.md": "NESTED_GUIDANCE",
      "AGENTS.md": "ROOT_GUIDANCE", ".gitignore": "ignored/\n", "notes.txt": "old notes\n",
    });
    const chat = await app.client.command("create_conversation", { title: ctx.id });
    assert.equal((await bindWorkspace(app, chat.id, root, "collaborate")).bindStatus, 200);
    const read = target => app.client.command("read_workspace_mention", { conversationId: chat.id, target });
    let measured;
    if (kind === "folder") {
      await mkdir(path.join(root, "src/node_modules/hidden"), { recursive: true });
      await writeFile(path.join(root, "src/node_modules/hidden/secret.txt"), "EXCLUDED");
      await writeFile(path.join(root, "src/.env"), "PRIVATE_DATA");
      measured = await read({ kind: "folder", path: "src" });
      assert.match(measured.content, /src\/nested\/main.rs/);
      assert.doesNotMatch(measured.content, /node_modules|PRIVATE_DATA|\.env/);
      assert.match(measured.content, /ROOT_GUIDANCE/);
    } else if (kind === "diff") {
      await writeFile(path.join(root, "notes.txt"), "new notes\n");
      measured = await read({ kind: "diff" });
      assert.match(measured.content, /old notes/);
      assert.match(measured.content, /new notes/);
      assert.match(measured.content, /notes.txt/);
      const head = git(root, "rev-parse", "HEAD").trim();
      assert.ok(measured.content.includes(head), "Git mention must identify the real latest commit underlying its dirty diff");
    } else {
      measured = await read({ kind: "file", path: "src/nested/main.rs" });
      assert.match(measured.content, /fn scenario_context/);
      assert.match(measured.content, /ROOT_GUIDANCE/);
      assert.match(measured.content, /NESTED_GUIDANCE/);
      assert.ok(measured.content.indexOf("ROOT_GUIDANCE") < measured.content.indexOf("NESTED_GUIDANCE"));
      await writeFile(path.join(root, "AGENTS.md"), "超额规则".repeat(20000));
      const refused = await app.client.commandRaw("read_workspace_mention", { conversationId: chat.id, target: { kind: "file", path: "src/nested/main.rs" } });
      assert.ok(refused.status >= 400);
      assert.match(refused.text, /32 KiB/);
      measured.rejectedOversizeStatus = refused.status;
    }
    return record(ctx, measured, { bytes: Buffer.byteLength(measured.content) });
  });
}
