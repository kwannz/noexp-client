/**
 * 职责：使用 `fast-check` 属性测试验证 `groupBotMeta` 编解码双向无损等价与头像派生不变量。
 * 边界与依赖：归属 `tests/props/`，经 `bundleHarness` 打包真实 `src/features/chat/groupBotMeta.ts` 验证。
 * 核心不变量/约束：对任意 Unicode 字符串（含伪造 `$bot` 前缀）均满足 `parse(encode(m)) === m`。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import fc from "fast-check";
import { bundleHarness } from "../helpers/ssr.mjs";

test("[ORCA-GROUP-PROP] parseBotProfileMeta(encodeBotProfileMeta(m)) is a lossless bijection across arbitrary Unicode strings", async (t) => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-group-bot-meta-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const mod = await bundleHarness(dir, "group-bot-meta", [
    'export * from "@/features/chat/groupBotMeta";',
  ]);

  const optStr = fc.oneof(
    fc.constant(null),
    fc.string(),
    fc.string().map((s) => `{"$bot":1,${s}`),
  );

  fc.assert(
    fc.property(optStr, optStr, optStr, fc.boolean(), (role, specialty, avatarColor, paused) => {
      const meta = { role, specialty, avatarColor, paused };
      const encoded = mod.encodeBotProfileMeta(meta);
      const decoded = mod.parseBotProfileMeta(encoded);
      assert.deepEqual(decoded, meta);
    }),
    { numRuns: 150 },
  );

  // Legacy plain role strings stay unwrapped.
  assert.equal(
    mod.encodeBotProfileMeta({ role: "architect", specialty: null, avatarColor: null, paused: false }),
    "architect",
  );
  assert.deepEqual(mod.parseBotProfileMeta("architect"), {
    role: "architect",
    specialty: null,
    avatarColor: null,
    paused: false,
  });

  // Deterministic avatar color & initials.
  const c1 = mod.resolveBotAvatarColor({ id: "leo", name: "Leo", role: null });
  const c2 = mod.resolveBotAvatarColor({ id: "leo", name: "Leo", role: null });
  assert.equal(c1.id, c2.id);
  assert.equal(mod.botInitials("Leo"), "LE");
  assert.equal(mod.botInitials("Growth Agent"), "GA");
});
