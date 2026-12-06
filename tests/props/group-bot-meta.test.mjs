/**
 * 职责：使用 `fast-check` 属性测试验证 `groupBotMeta` 编解码双向无损等价、默认成员首字母不冲突及 `SavedBotProfile` 目录 CRUD 不变量。
 * 边界与依赖：归属 `tests/props/`，经 `bundleHarness` 打包真实 `src/features/chat/groupBotMeta.ts` 验证。
 * 核心不变量/约束：对任意 Unicode 字符串与可选扩展字段均满足 `parse(encode(m)) === m`；可复用 Bot 目录 upsert/delete 幂等且有序。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import fc from "fast-check";
import { bundleHarness } from "../helpers/ssr.mjs";

function installMemoryStorage() {
  const store = new Map();
  const mock = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => { store.set(String(k), String(v)); },
    removeItem: (k) => { store.delete(k); },
    clear: () => { store.clear(); },
    key: (i) => Array.from(store.keys())[i] ?? null,
    get length() { return store.size; },
  };
  Object.defineProperty(globalThis, "localStorage", {
    value: mock,
    configurable: true,
    writable: true,
  });
  return mock;
}

test("[ORCA-GROUP-PROP] parseBotProfileMeta(encodeBotProfileMeta(m)) is a lossless bijection across all extended fields", async (t) => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-group-bot-meta-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const mod = await bundleHarness(dir, "group-bot-meta", [
    'export * from "@/features/chat/groupBotMeta";',
  ]);

  const optNullStr = fc.oneof(
    fc.constant(null),
    fc.string(),
    fc.string().map((s) => `{"$bot":1,${s}`),
  );
  const optUndefStr = fc.oneof(
    fc.constant(undefined),
    fc.string(),
    fc.string().map((s) => `{"$bot":1,${s}`),
  );
  const optUndefBool = fc.oneof(fc.constant(undefined), fc.boolean());

  fc.assert(
    fc.property(
      optNullStr,
      optNullStr,
      optNullStr,
      fc.boolean(),
      optUndefStr,
      optUndefBool,
      optUndefStr,
      optUndefStr,
      (role, specialty, avatarColor, paused, systemPrompt, allowMcp, homeConversationId, botKey) => {
        const meta = {
          role,
          specialty,
          avatarColor,
          paused,
          ...(systemPrompt !== undefined ? { systemPrompt } : {}),
          ...(allowMcp !== undefined ? { allowMcp } : {}),
          ...(homeConversationId !== undefined ? { homeConversationId } : {}),
          ...(botKey !== undefined ? { botKey } : {}),
        };
        const encoded = mod.encodeBotProfileMeta(meta);
        const decoded = mod.parseBotProfileMeta(encoded);
        assert.deepEqual(decoded, meta);
      },
    ),
    { numRuns: 200 },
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

  // Deterministic avatar color & distinct default starter initials (Leo / Nova -> LE / NO).
  const c1 = mod.resolveBotAvatarColor({ id: "leo", name: "Leo", role: null });
  const c2 = mod.resolveBotAvatarColor({ id: "leo", name: "Leo", role: null });
  assert.equal(c1.id, c2.id);
  assert.equal(mod.botInitials("Leo"), "LE");
  assert.equal(mod.botInitials("Nova"), "NO");
  assert.equal(mod.botInitials("Growth Agent"), "GA");

  const defaults = mod.createDefaultGroupBots([], "gpt-4o");
  assert.equal(defaults.length, 2);
  assert.equal(defaults[0].name, "Leo");
  assert.equal(defaults[1].name, "Nova");
  assert.notEqual(mod.botInitials(defaults[0].name), mod.botInitials(defaults[1].name));
});

test("[ORCA-GROUP-PROP] SavedBotProfile localStorage directory CRUD preserves entries and supports upsert/delete", async (t) => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-group-bot-dir-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const prevStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  t.after(() => {
    if (prevStorage) Object.defineProperty(globalThis, "localStorage", prevStorage);
    else delete globalThis.localStorage;
  });

  const storage = installMemoryStorage();
  const mod = await bundleHarness(dir, "group-bot-dir", [
    'export * from "@/features/chat/groupBotMeta";',
  ]);

  const nonEmptyKey = fc.string({ minLength: 1, maxLength: 24 }).filter((s) => s.trim().length > 0);
  const nonEmptyName = fc.string({ minLength: 1, maxLength: 32 }).filter((s) => s.trim().length > 0);
  const opArb = fc.oneof(
    fc.record({
      kind: fc.constant("upsert"),
      botKey: nonEmptyKey,
      name: nonEmptyName,
      role: fc.oneof(fc.constant(null), fc.string({ maxLength: 30 })),
      specialty: fc.oneof(fc.constant(null), fc.string({ maxLength: 60 })),
      avatarColor: fc.oneof(fc.constant(null), fc.constantFrom("terracotta", "cobalt", "emerald", "violet")),
      modelId: fc.string({ maxLength: 30 }),
      systemPrompt: fc.oneof(fc.constant(undefined), fc.string({ maxLength: 80 })),
      allowMcp: fc.oneof(fc.constant(undefined), fc.boolean()),
      homeConversationId: fc.oneof(fc.constant(undefined), fc.string({ maxLength: 24 })),
    }),
    fc.record({
      kind: fc.constant("delete"),
      botKey: nonEmptyKey,
    }),
  );

  fc.assert(
    fc.property(fc.array(opArb, { minLength: 1, maxLength: 25 }), (ops) => {
      storage.clear();
      const expected = new Map();
      let tick = 1;
      for (const op of ops) {
        if (op.kind === "upsert") {
          const updatedAt = `2026-12-07T00:00:${String(tick++).padStart(2, "0")}.000Z`;
          const key = op.botKey.trim();
          const profile = {
            botKey: key,
            name: op.name.trim(),
            role: op.role,
            specialty: op.specialty,
            avatarColor: op.avatarColor,
            modelId: op.modelId,
            updatedAt,
            ...(op.systemPrompt !== undefined ? { systemPrompt: op.systemPrompt } : {}),
            ...(op.allowMcp !== undefined ? { allowMcp: op.allowMcp } : {}),
            ...(op.homeConversationId !== undefined ? { homeConversationId: op.homeConversationId } : {}),
          };
          mod.upsertSavedBotProfile(profile);
          expected.set(key, profile);
        } else {
          const key = op.botKey.trim();
          mod.deleteSavedBotProfile(key);
          expected.delete(key);
        }
      }
      const loaded = mod.loadSavedBotProfiles();
      assert.equal(loaded.length, expected.size);
      for (const item of loaded) {
        assert.deepEqual(item, expected.get(item.botKey));
      }
      for (let i = 1; i < loaded.length; i += 1) {
        assert.ok(loaded[i - 1].updatedAt >= loaded[i].updatedAt);
      }
    }),
    { numRuns: 80 },
  );
});
