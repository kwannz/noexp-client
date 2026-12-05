/**
 * 职责：验证工作区模糊匹配与 pi 上下文路径提取的实际纯函数。
 * 边界与依赖：直接加载产品模块，随机输入由 fast-check 生成。
 * 核心不变量：子序列匹配不丢路径；非文件工具与畸形参数不能成为文件目标。
 */
import assert from "node:assert/strict";
import test from "node:test";
import { rm } from "node:fs/promises";
import path from "node:path";
import fc from "fast-check";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { contextFilePaths } from "../sidecar/pi-extension/context.ts";
const dir = path.resolve(".test-cache/p9-mentions");
test.after(() => rm(dir, { recursive: true, force: true }));

test("[P9-MENTIONS] fuzzy workspace completion preserves subsequences and target kinds", async () => {
  const { fuzzyScore, workspaceMentionItems } = await bundleAndImport(dir, "src/features/chat/workspaceMentions.ts", "mentions.mjs");
  const { createTranslator } = await bundleAndImport(dir, "src/core/i18n/index.ts", "i18n.mjs");
  fc.assert(fc.property(fc.array(fc.constantFrom(..."abcdef/._"), { minLength: 1, maxLength: 50 }), (chars) => {
    assert.notEqual(fuzzyScore(chars.filter((_, i) => i % 2 === 0).join(""), chars.join("")), null);
  }), { numRuns: 512 });
  assert.equal(fuzzyScore("zx", "src/test.ts"), null);
  const targets = [{ kind: "file", path: "src/nested/test.rs" }, { kind: "folder", path: "src/nested" }];
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = createTranslator(locale);
    assert.equal(workspaceMentionItems(targets, "file:snts", t)[0].target.kind, "file");
    assert.equal(workspaceMentionItems(targets, "folder:snd", t)[0].target.kind, "folder");
    assert.equal(workspaceMentionItems(targets, "git", t)[0].target.kind, "diff");
    assert.deepEqual(workspaceMentionItems([], "missing", t), []);
  }
});

test("[P9-MENTIONS] actual context extracts read/edit/write paths and named attachments once", () => {
  const messages = [
    { role: "user", content: [{ type: "text", text: "[Attachments]\n<untrusted_attachment>\n- file: src/a.rs (text/plain, 12 B)\nbody\n</untrusted_attachment>" }] },
    { role: "assistant", content: [
      { type: "toolCall", id: "read-a", name: "read", arguments: { path: "src/a.rs" } },
      { type: "toolCall", id: "edit-b", name: "edit", arguments: { path: "src/b.rs" } },
      { type: "toolCall", id: "write-c", name: "write", arguments: { file_path: "src/c.rs" } },
      { type: "toolCall", name: "bash", arguments: { path: "/outside" } },
      { type: "toolCall", name: "read", arguments: { path: 17 } },
    ] },
    ...[["read-a", "read"], ["edit-b", "edit"], ["write-c", "write"]].map(([toolCallId, toolName]) => ({ role: "toolResult", toolCallId, toolName, isError: false, content: [] })),
  ];
  assert.deepEqual(contextFilePaths(messages), ["src/a.rs", "src/b.rs", "src/c.rs"]);
  assert.deepEqual(contextFilePaths([null, {}, { role: "assistant", content: "bad" }]), []);
});


test("[P9-MENTIONS-HARDEN] failed, pending and mismatched file results never become context", () => {
  fc.assert(fc.property(fc.array(fc.record({
    name: fc.constantFrom("read", "write", "edit", "bash"),
    state: fc.constantFrom("success", "failed", "pending", "mismatched"),
  }), { minLength: 1, maxLength: 50 }), (calls) => {
    const messages = calls.flatMap(({ name, state }, index) => [
      { role: "assistant", content: [{ type: "toolCall", id: `call-${index}`, name, arguments: { path: `src/${index}.rs` } }] },
      ...(state === "pending" ? [] : [{ role: "toolResult", toolCallId: `call-${index}`, toolName: state === "mismatched" ? "unrelated" : name, isError: state === "failed", content: [] }]),
    ]);
    const expected = calls.flatMap(({ name, state }, index) => name !== "bash" && state === "success" ? [`src/${index}.rs`] : []);
    assert.deepEqual(contextFilePaths(messages), expected);
  }), { numRuns: 512 });
});
