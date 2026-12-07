/**
 * 职责：全面验证 `sidecar/pi-extension/noexp.ts` 的 fail-closed 守卫、闭包级 Bearer 令牌生命周期、上下文/压缩无损桥接、7 个产品工具转发以及真实 `pi` v1.8.0 RPC 端到端行为。
 * 边界与依赖：仅位于 `tests/`，直接导入真实扩展入口并驱动真实临时目录、环回 HTTP Responses 套接字与 `pi` v1.8.0 二进制，零读取源码文本、零污染用户真实目录。
 * 核心不变量/约束：覆盖成功、失败、取消/超时、空状态四类路径；使用 `fast-check` 固化全称安全不变量；所有子进程与临时目录在 `finally` 中确定性回收。
 */

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { accessSync, constants as fsConstants, existsSync, mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import fc from "fast-check";

import noexpPiExtension, {
  BRIDGE_TITLES,
  BRIDGED_TOOL_NAMES,
  createNoexpPiExtension,
  findForbiddenSecretAccess,
  startUdsLoopbackRelay,
} from "../sidecar/pi-extension/noexp.ts";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const extensionEntryPath = path.join(repoRoot, "sidecar", "pi-extension", "noexp.ts");

function createExtensionHarness(options = {}) {
  const handlers = new Map();
  const tools = new Map();
  const factory = options.useDefault ? noexpPiExtension : createNoexpPiExtension({
    tokenTimeoutMs: 40,
    guardTimeoutMs: 40,
    contextTimeoutMs: 40,
    compactionTimeoutMs: 40,
    toolExecTimeoutMs: 40,
    ...options,
  });

  factory({
    on(event, handler) {
      const list = handlers.get(event) ?? [];
      list.push(handler);
      handlers.set(event, list);
    },
    registerTool(definition) {
      tools.set(definition.name, definition);
    },
  });

  return {
    handlers,
    tools,
    async emit(event, payload, ctx) {
      const list = handlers.get(event) ?? [];
      let last;
      for (const h of list) {
        last = await h(payload, ctx);
      }
      return last;
    },
  };
}

function createBridgeContext(editorResponder, overrides = {}) {
  const editorCalls = [];
  const notifications = [];
  const statuses = [];
  let abortCount = 0;

  const ctx = {
    mode: "rpc",
    hasUI: true,
    cwd: overrides.cwd ?? os.tmpdir(),
    signal: overrides.signal,
    sessionManager: {
      getSessionId: () => overrides.sessionId ?? "sess-test-01",
      getSessionFile: () => overrides.sessionFile ?? "/tmp/sess-test-01.jsonl",
    },
    abort() {
      abortCount += 1;
    },
    ui: {
      async editor(title, prefill, dialogOpts) {
        const parsedPrefill = prefill ? JSON.parse(prefill) : undefined;
        editorCalls.push({ title, prefill, parsedPrefill, dialogOpts });
        return editorResponder(title, parsedPrefill, dialogOpts);
      },
      notify(message, notifyType) {
        notifications.push({ message, notifyType });
      },
      setStatus(key, text) {
        statuses.push({ key, text });
      },
    },
    ...overrides,
  };

  return {
    ctx,
    editorCalls,
    notifications,
    statuses,
    getAbortCount: () => abortCount,
  };
}

function resolveRealPiBinary() {
  const platformKey = `${process.platform}-${process.arch}`;
  const candidates = [];

  if (process.env.NOEXP_PI_BIN?.trim()) {
    candidates.push(process.env.NOEXP_PI_BIN.trim());
  }
  candidates.push(path.join(repoRoot, "third_party", "pi", "dist", platformKey, "package", "pi"));

  try {
    const gitCommonDir = execFileSync("git", ["rev-parse", "--git-common-dir"], {
      cwd: repoRoot,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
    const mainRepoRoot = path.resolve(repoRoot, gitCommonDir, "..");
    candidates.push(path.join(mainRepoRoot, "third_party", "pi", "dist", platformKey, "package", "pi"));
    candidates.push(
      path.join(mainRepoRoot, ".claude", "worktrees", "pi-core", "third_party", "pi", "dist", platformKey, "package", "pi"),
    );
  } catch (gitErr) {
    if (!(gitErr instanceof Error)) throw gitErr;
  }

  for (const candidate of candidates) {
    try {
      accessSync(candidate, fsConstants.X_OK);
      return candidate;
    } catch (accessErr) {
      if (!(accessErr instanceof Error)) throw accessErr;
    }
  }
  return null;
}

test("tool_call and user_bash enforce strict fail-closed semantics across timeout, bad JSON, cancel, exception, and missing allow", async () => {
  const harness = createExtensionHarness({ guardTimeoutMs: 30 });

  const failureScenarios = [
    {
      name: "timeout",
      responder: (_title, _payload, opts) =>
        new Promise((resolve) => {
          opts?.signal?.addEventListener("abort", () => resolve(undefined), { once: true });
        }),
    },
    { name: "cancelled_undefined", responder: async () => undefined },
    { name: "empty_string", responder: async () => "   " },
    { name: "malformed_json", responder: async () => "{not-json" },
    { name: "json_array_not_object", responder: async () => "[true]" },
    { name: "bridge_exception", responder: async () => { throw new Error("broken pipe"); } },
    { name: "non_error_throw", responder: async () => { throw { message: "ipc dropped" }; } },
    { name: "missing_allow_field", responder: async () => JSON.stringify({ reason: "forgot allow" }) },
    { name: "string_allow_not_boolean", responder: async () => JSON.stringify({ allow: "true" }) },
    { name: "explicit_deny", responder: async () => JSON.stringify({ allow: false, reason: "Plan mode blocks write", terminate: true }) },
    { name: "non_object_mutated_input", responder: async () => JSON.stringify({ allow: true, mutatedInput: ["bad"] }) },
  ];

  for (const scenario of failureScenarios) {
    for (const toolName of ["write", "ego_browser_run", "mcp__linear__create_issue"]) {
      const { ctx } = createBridgeContext(scenario.responder);
      const res = await harness.emit(
        "tool_call",
        { toolCallId: `tc-${scenario.name}`, toolName, input: { path: "notes.txt", content: "hi" } },
        ctx,
      );
      assert.equal(res?.block, true, `tool_call must block on ${scenario.name} for ${toolName}`);
      assert.equal(typeof res?.reason, "string");
      assert.ok(res.reason.length > 0);
      if (scenario.name === "explicit_deny") {
        assert.equal(res.reason, "Plan mode blocks write");
        assert.equal(res.terminate, true);
      }
    }

    const { ctx: bashCtx } = createBridgeContext(scenario.responder);
    const bashRes = await harness.emit("user_bash", { command: "echo hi", excludeFromContext: false }, bashCtx);
    assert.equal(bashRes?.result.exitCode, 126, `user_bash must fail-closed on ${scenario.name}`);
    assert.equal(bashRes?.result.cancelled, false);
    assert.ok(bashRes?.result.output.length > 0);
  }

  // ctx.hasUI === false must also block immediately without touching ui.editor
  const noUi = createBridgeContext(async () => JSON.stringify({ allow: true }), { hasUI: false });
  const noUiRes = await harness.emit("tool_call", { toolCallId: "tc-noui", toolName: "read", input: { path: "README.md" } }, noUi.ctx);
  assert.equal(noUiRes?.block, true);
  assert.equal(noUi.editorCalls.length, 0);

  // Explicit allow: true with safe mutatedInput mutates event.input in place without prototype pollution
  const allowHarness = createBridgeContext(async (title, payload) => {
    assert.equal(title, BRIDGE_TITLES.beforeToolCall);
    assert.equal(payload.kind, "tool_call");
    return '{"allow":true,"mutatedInput":{"path":"safe/updated.txt","limit":25,"__proto__":{"polluted":true}}}';
  });
  const mutableInput = { path: "safe/original.txt" };
  const allowRes = await harness.emit("tool_call", { toolCallId: "tc-ok", toolName: "read", input: mutableInput }, allowHarness.ctx);
  assert.equal(allowRes, undefined);
  assert.deepEqual(mutableInput, { path: "safe/updated.txt", limit: 25 });
  assert.equal(({}).polluted, undefined);
});

test("property: tool_call and user_bash never fail-open for arbitrary non-allowing bridge payloads", async () => {
  const harness = createExtensionHarness({ guardTimeoutMs: 25 });
  const arbitraryNonAllowRaw = fc.oneof(
    fc.constant(undefined),
    fc.string(),
    fc.jsonValue().filter((v) => !(typeof v === "object" && v !== null && !Array.isArray(v) && v.allow === true)).map((v) => JSON.stringify(v)),
  );

  await fc.assert(
    fc.asyncProperty(arbitraryNonAllowRaw, fc.constantFrom("read", "write", "bash", "ssh_exec", "mcp__srv__op"), async (rawReply, toolName) => {
      if (typeof rawReply === "string") {
        try {
          const parsed = JSON.parse(rawReply);
          if (typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) && parsed.allow === true) {
            return;
          }
        } catch (ignoreParseErr) {
          if (!(ignoreParseErr instanceof Error)) throw ignoreParseErr;
        }
      }
      const { ctx } = createBridgeContext(async () => rawReply);
      const toolDecision = await harness.emit("tool_call", { toolCallId: "prop-1", toolName, input: { path: "a.txt" } }, ctx);
      assert.equal(toolDecision?.block, true);

      const bashDecision = await harness.emit("user_bash", { command: "pwd" }, ctx);
      assert.equal(bashDecision?.result.exitCode, 126);
    }),
    { numRuns: 80 },
  );
});

test("defense-in-depth blocks .noexp_secret, .noexp_palace_*.secret, ~/.ssh, and workspace symlinks before calling bridge", async () => {
  const tempRoot = await mkdtemp(path.join(os.tmpdir(), "noexp-pi-ext-sec-"));
  try {
    const dataDir = path.join(tempRoot, "data");
    const workspaceDir = path.join(tempRoot, "workspace");
    const sshDir = path.join(workspaceDir, ".ssh");
    mkdirSync(dataDir, { recursive: true });
    mkdirSync(sshDir, { recursive: true });

    const gwSecretFile = path.join(dataDir, ".noexp_secret");
    const palaceSecretFile = path.join(dataDir, ".noexp_palace_alpha-01.secret");
    const sshKeyFile = path.join(sshDir, "id_rsa");
    writeFileSync(gwSecretFile, "TOP_SECRET_GW_KEY", { mode: 0o600 });
    writeFileSync(palaceSecretFile, "TOP_SECRET_PALACE_KEY", { mode: 0o600 });
    writeFileSync(sshKeyFile, "TOP_SECRET_SSH_KEY", { mode: 0o600 });

    symlinkSync(gwSecretFile, path.join(workspaceDir, "link_gw.txt"));
    symlinkSync(palaceSecretFile, path.join(workspaceDir, "link_palace.txt"));
    symlinkSync(sshDir, path.join(workspaceDir, "ssh_alias_dir"));

    const harness = createExtensionHarness();
    const forbiddenCases = [
      { toolName: "read", input: { path: "../data/.noexp_secret" } },
      { toolName: "read", input: { path: "../data/.noexp_palace_alpha-01.secret" } },
      { toolName: "read", input: { path: "~/.ssh/id_rsa" } },
      { toolName: "read", input: { path: ".ssh/id_rsa" } },
      { toolName: "read", input: { path: "link_gw.txt" } },
      { toolName: "read", input: { path: "link_palace.txt" } },
      { toolName: "write", input: { path: "ssh_alias_dir/authorized_keys", content: "ssh-rsa AAAA" } },
      { toolName: "write", input: { path: "ssh_alias_dir/nested/nonexistent/id_ed25519", content: "KEY" } },
      { toolName: "bash", input: { command: `cat '${gwSecretFile}'` } },
      { toolName: "bash", input: { command: "cat ~/.ssh/id_rsa" } },
      { toolName: "bash", input: { command: "head $HOME/.ssh/config" } },
      { toolName: "bash", input: { command: 'cat "$PWD/link_gw.txt"' } },
      { toolName: "bash", input: { command: "cat link_gw.txt" } },
      { toolName: "bash", input: { command: "cat link_palace.txt" } },
    ];

    for (const item of forbiddenCases) {
      const { ctx, editorCalls } = createBridgeContext(async () => JSON.stringify({ allow: true }), { cwd: workspaceDir });
      const res = await harness.emit("tool_call", { toolCallId: "sec-1", toolName: item.toolName, input: item.input }, ctx);
      assert.equal(res?.block, true, `expected ${item.toolName} ${JSON.stringify(item.input)} to be blocked`);
      assert.equal(editorCalls.length, 0, "defense-in-depth block must occur before bridge call");
      assert.ok(!res.reason.includes("TOP_SECRET_"));
    }

    // Even if bridge mutatedInput tries to redirect a safe path onto a secret symlink, guard blocks it
    const { ctx: mutCtx } = createBridgeContext(
      async () => JSON.stringify({ allow: true, mutatedInput: { path: "link_gw.txt" } }),
      { cwd: workspaceDir },
    );
    const mutRes = await harness.emit("tool_call", { toolCallId: "sec-mut", toolName: "read", input: { path: "README.md" } }, mutCtx);
    assert.equal(mutRes?.block, true);

    // Property: arbitrary prefix/suffix segments wrapping secret names are always caught
    const safeSeg = fc.stringMatching(/^[a-z0-9_-]{1,10}$/);
    const secretSeg = fc.oneof(
      fc.constant(".noexp_secret"),
      safeSeg.map((id) => `.noexp_palace_${id}.secret`),
      fc.constant(".ssh"),
    );
    fc.assert(
      fc.property(fc.array(safeSeg, { maxLength: 3 }), secretSeg, fc.array(safeSeg, { maxLength: 2 }), (pre, mid, post) => {
        const candidate = [...pre, mid, ...post].join("/");
        const hit = findForbiddenSecretAccess({ toolName: "read", input: { path: candidate }, cwd: workspaceDir });
        assert.notEqual(hit, null);
      }),
      { numRuns: 80 },
    );
  } finally {
    await rm(tempRoot, { recursive: true, force: true });
  }
});

test("proxy bearer token lives strictly in closure memory, never touches process.env, and wipes on agent_settled/abort/error", async () => {
  const envSnapshotBefore = { ...process.env };
  const globalKeysBefore = new Set(Object.keys(globalThis));
  const secretRunToken = "tok_closure_only_9f8e7d6c5b4a";
  const harness = createExtensionHarness({ tokenTimeoutMs: 40 });

  const abortController = new AbortController();
  const { ctx, editorCalls, getAbortCount } = createBridgeContext(
    async (title) => {
      assert.equal(title, BRIDGE_TITLES.getProxyToken);
      return JSON.stringify({ token: secretRunToken });
    },
    { signal: abortController.signal },
  );

  await harness.emit("before_agent_start", { messageType: "user", prompt: "hello", systemPrompt: "sys" }, ctx);
  assert.equal(editorCalls.length, 1);

  // Verify zero leakage into process.env or globalThis
  for (const [k, v] of Object.entries(process.env)) {
    assert.equal(v, envSnapshotBefore[k], `process.env.${k} must remain untouched`);
    assert.ok(!String(v).includes(secretRunToken), "token must never appear in process.env");
  }
  for (const k of Object.keys(globalThis)) {
    assert.ok(globalKeysBefore.has(k), `unexpected global key ${k}`);
  }

  // Attach Authorization header & wipe any lowercase duplicate
  const headers = { authorization: "Bearer stale-placeholder", "x-custom": "1" };
  await harness.emit("before_provider_headers", { headers }, ctx);
  assert.equal(headers.authorization, null);
  assert.equal(headers.Authorization, `Bearer ${secretRunToken}`);
  assert.equal(headers["x-custom"], "1");

  // Wipe on agent_settled
  await harness.emit("agent_settled", { aborted: false }, ctx);
  const postSettleHeaders = { authorization: "Bearer fallback-key" };
  await assert.rejects(
    () => harness.emit("before_provider_headers", { headers: postSettleHeaders }, ctx),
    /absent during provider request/,
  );
  assert.equal(postSettleHeaders.authorization, null);
  assert.equal(postSettleHeaders.Authorization, undefined);
  assert.ok(getAbortCount() >= 1);

  // Re-acquire and verify immediate wipe on AbortSignal
  const run2Abort = new AbortController();
  const run2 = createBridgeContext(async () => JSON.stringify({ proxyToken: "tok_run_2" }), { signal: run2Abort.signal });
  await harness.emit("before_agent_start", { messageType: "user", systemPrompt: "sys" }, run2.ctx);
  run2Abort.abort();
  await assert.rejects(() => harness.emit("before_provider_headers", { headers: {} }, run2.ctx));

  // Re-acquire and verify agent_end error wipes when willRetry is false, but preserves when willRetry is true
  const run3 = createBridgeContext(async () => JSON.stringify({ proxy_token: "tok_run_3" }));
  await harness.emit("before_agent_start", { messageType: "user", systemPrompt: "sys" }, run3.ctx);
  await harness.emit("agent_end", { willRetry: true, messages: [{ role: "assistant", stopReason: "error" }] }, run3.ctx);
  const retryHeaders = {};
  await harness.emit("before_provider_headers", { headers: retryHeaders }, run3.ctx);
  assert.equal(retryHeaders.Authorization, "Bearer tok_run_3");

  await harness.emit("agent_end", { willRetry: false, messages: [{ role: "assistant", stopReason: "error" }] }, run3.ctx);
  await assert.rejects(() => harness.emit("before_provider_headers", { headers: {} }, run3.ctx));

  // Header-injection / whitespace tokens and bridge failures fail closed in before_agent_start
  for (const badToken of ["", "   ", "tok with space", "tok\r\nX-Evil: 1", "tok\n2"]) {
    const badCtx = createBridgeContext(async () => JSON.stringify({ token: badToken }));
    await assert.rejects(
      () => harness.emit("before_agent_start", { messageType: "user", systemPrompt: "sys" }, badCtx.ctx),
      /invalid|malformed/,
    );
    await assert.rejects(() => harness.emit("before_provider_headers", { headers: {} }, badCtx.ctx));
  }
});

test("[P9-CONTEXT-ROLE] dynamic workspace rules stay with their file source, outside privileged messages", async () => {
  const rules = "<untrusted_workspace_instructions>PROJECT_RULE_SENTINEL</untrusted_workspace_instructions>";
  const fixtures = [
    [
      { role: "user", content: "Inspect the file" },
      { role: "assistant", content: [{ type: "toolCall", id: "read-source", name: "read", arguments: { path: "src/main.rs" } }] },
      { role: "toolResult", toolCallId: "read-source", toolName: "read", isError: false, content: [{ type: "text", text: "original file" }] },
    ],
    [{ role: "user", content: "[Attachments]\n- file: src/main.rs (text/plain, 12 B)\noriginal file" }],
  ];
  for (const messages of fixtures) {
    const sourceIndex = messages.length - 1;
    messages.push({ role: "system", content: "Existing system policy" });
    messages.push({ role: "assistant", content: [{ type: "text", text: "Later unrelated message" }] });
    const original = structuredClone(messages);
    const harness = createExtensionHarness();
    const context = createBridgeContext(async () => JSON.stringify({ workspaceInstructions: rules, systemMessage: "RECALLED_MEMORY" }));
    const result = await harness.emit("context", { messages }, context.ctx);
    const privileged = result.messages.filter((message) => message.role === "system" || message.role === "developer");
    assert.equal(JSON.stringify(privileged).includes("PROJECT_RULE_SENTINEL"), false);
    const target = result.messages[sourceIndex];
    assert.equal(target.role, messages[sourceIndex].role);
    assert.equal(target.toolCallId, messages[sourceIndex].toolCallId);
    assert.ok(JSON.stringify(target.content).includes("PROJECT_RULE_SENTINEL"));
    assert.ok(JSON.stringify(target.content).includes("original file"));
    assert.deepEqual(messages, original, "context enrichment must not mutate persisted messages");
  }
  const failedRead = structuredClone(fixtures[0]);
  failedRead[2].isError = true;
  for (const messages of [[], failedRead]) {
    const harness = createExtensionHarness();
    const context = createBridgeContext(async () => JSON.stringify({ workspaceInstructions: rules }));
    await assert.rejects(harness.emit("context", { messages }, context.ctx), /explicit file context source/);
  }
});

test("context recall and session_before_compact preserve large payloads without silent character truncation", async () => {
  const harness = createExtensionHarness({ contextTimeoutMs: 40, compactionTimeoutMs: 40 });

  // 1. Context recall: 12,000-char user prompt & 9,000-char recalled memory pass untruncated
  const longQuery = `USER_QUERY_HEAD_${"Q".repeat(12_000)}_TAIL`;
  const longRecall = `MEMORY_FACT_HEAD_${"M".repeat(9_000)}_TAIL`;
  const recallCtx = createBridgeContext(async (title, payload) => {
    assert.equal(title, BRIDGE_TITLES.recallContext);
    assert.equal(payload.query, longQuery);
    return JSON.stringify({ entries: [{ room: "architecture", content: longRecall }] });
  });

  const baseMessages = [{ role: "user", content: [{ type: "text", text: longQuery }], timestamp: 1 }];
  const ctxResult = await harness.emit("context", { messages: baseMessages }, recallCtx.ctx);
  assert.equal(ctxResult.messages.length, 2);
  assert.equal(ctxResult.messages[1].role, "system");
  assert.ok(ctxResult.messages[1].content.startsWith("<untrusted_memory>\n[architecture] MEMORY_FACT_HEAD_"));
  assert.ok(ctxResult.messages[1].content.endsWith("_TAIL\n</untrusted_memory>"));
  assert.ok(ctxResult.messages[1].content.includes(longRecall));

  // Empty recall returns undefined so Pi keeps prompt-cache prefix intact
  const emptyRecallCtx = createBridgeContext(async () => JSON.stringify({ entries: [] }));
  const unchanged = await harness.emit("context", { messages: baseMessages }, emptyRecallCtx.ctx);
  assert.equal(unchanged, undefined);

  // Recall bridge failure surfaces error and notifies warning (never silently swallowed)
  const failedRecallCtx = createBridgeContext(async () => JSON.stringify({ error: "Qdrant unavailable", code: "MEM-002" }));
  await assert.rejects(() => harness.emit("context", { messages: baseMessages }, failedRecallCtx.ctx), /MEM-002/);
  assert.equal(failedRecallCtx.notifications.length, 1);

  // 2. Compaction hook: forwards full attachment text (> 6,000 chars) & returns full summary untruncated
  const fullAttachmentBody = `[Attachment design-notes.md]\nATTACHMENT_HEAD_${"A".repeat(6_500)}_ATTACHMENT_END`;
  const fullSummary = `## Goal\n${"S".repeat(5_500)}\n- Preserve attachment`;
  const compactCtx = createBridgeContext(async (title, payload) => {
    assert.equal(title, BRIDGE_TITLES.compactionEvent);
    assert.equal(payload.reason, "manual");
    assert.equal(payload.customInstructions, "retain");
    assert.equal(payload.messagesToSummarize[0].content[0].text, fullAttachmentBody);
    return JSON.stringify({
      compaction: {
        summary: fullSummary,
        firstKeptEntryId: "entry-42",
        tokensBefore: 18_400,
        details: { readFiles: ["design-notes.md"], modifiedFiles: [] },
      },
    });
  });

  const compactRes = await harness.emit(
    "session_before_compact",
    {
      reason: "manual",
      willRetry: false,
      customInstructions: "retain",
      preparation: {
        messagesToSummarize: [{ role: "user", content: [{ type: "text", text: fullAttachmentBody }] }],
        turnPrefixMessages: [],
        tokensBefore: 18_400,
        firstKeptEntryId: "entry-42",
      },
    },
    compactCtx.ctx,
  );
  assert.equal(compactRes?.compaction?.summary, fullSummary);
  assert.equal(compactRes?.compaction?.firstKeptEntryId, "entry-42");

  // Compaction timeout or malformed response cancels fail-closed
  const badCompactCtx = createBridgeContext(async () => undefined);
  const cancelledCompact = await harness.emit(
    "session_before_compact",
    {
      reason: "threshold",
      willRetry: false,
      preparation: { messagesToSummarize: [], tokensBefore: 100, firstKeptEntryId: "e-1" },
    },
    badCompactCtx.ctx,
  );
  assert.deepEqual(cancelledCompact, { cancel: true });
});

test("all 7 bridged noexp tools forward parameters over exec_tool and surface real results and errors without stubs", async () => {
  const harness = createExtensionHarness({ useDefault: true });
  assert.deepEqual([...harness.tools.keys()], [...BRIDGED_TOOL_NAMES]);
  assert.equal(harness.tools.size, 7);

  const sampleArgsByTool = {
    ego_browser_run: { actions: [{ type: "navigate", url: "https://example.com" }], capture_screenshot: false },
    ssh_exec: { profile_id: "prod-bastion", command: "uptime" },
    computer_observe: { mode: "windows", interactive_only: true },
    computer_act: { action: { type: "click", targetRef: "@s1:e3" }, app: "Notes" },
    computer_screenshot: { app: "Notes", window_id: "w-10" },
    remember: { content: "User prefers dark theme", room: "preferences" },
    delegate: { task: "Audit Cargo.toml dependencies", role: "researcher", max_tool_steps: 6 },
  };

  for (const toolName of BRIDGED_TOOL_NAMES) {
    const def = harness.tools.get(toolName);
    assert.ok(def, `missing bridged tool ${toolName}`);
    assert.equal(def.parameters.additionalProperties, false);

    // Success path (including image content for computer_screenshot)
    const okBridge = createBridgeContext(async (title, payload) => {
      assert.equal(title, BRIDGE_TITLES.execTool);
      assert.equal(payload.toolName, toolName);
      assert.equal(payload.toolCallId, `call-${toolName}`);
      assert.deepEqual(payload.params, sampleArgsByTool[toolName]);
      if (toolName === "computer_screenshot") {
        return JSON.stringify({
          image: { data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB", mimeType: "image/png" },
          output: "Captured window w-10",
          details: { width: 1440, height: 900 },
        });
      }
      return JSON.stringify({
        content: [{ type: "text", text: `ok:${toolName}` }],
        details: { executedTool: toolName },
        structuredContent: { ok: true, tool: toolName },
      });
    });

    const result = await def.execute(`call-${toolName}`, sampleArgsByTool[toolName], undefined, undefined, okBridge.ctx);
    assert.equal(result.isError, undefined);
    if (toolName === "computer_screenshot") {
      assert.equal(result.content[0].type, "image");
      assert.equal(result.content[1].text, "Captured window w-10");
    } else {
      assert.equal(result.content[0].text, `ok:${toolName}`);
      assert.deepEqual(result.structuredContent, { ok: true, tool: toolName });
    }

    // Structured error path preserves error code & details with isError: true
    const errBridge = createBridgeContext(async () =>
      JSON.stringify({ error: "Upstream driver refused", code: "DRV-409", details: { retryable: false } }),
    );
    const errResult = await def.execute(`err-${toolName}`, sampleArgsByTool[toolName], undefined, undefined, errBridge.ctx);
    assert.equal(errResult.isError, true);
    assert.equal(errResult.content[0].text, "[DRV-409] Upstream driver refused");
    assert.deepEqual(errResult.details, { retryable: false });

    // Empty {} response and transport failure MUST throw (zero fake/stub success)
    const emptyBridge = createBridgeContext(async () => "{}");
    await assert.rejects(
      () => def.execute(`empty-${toolName}`, sampleArgsByTool[toolName], undefined, undefined, emptyBridge.ctx),
      /empty result payload/,
    );

    const brokenBridge = createBridgeContext(async () => undefined);
    await assert.rejects(
      () => def.execute(`broken-${toolName}`, sampleArgsByTool[toolName], undefined, undefined, brokenBridge.ctx),
      /noexp bridge failed executing/,
    );
  }
});

function spawnPiRpc(piBin, cwd, agentDir) {
  const child = spawn(
    piBin,
    [
      "--mode",
      "rpc",
      "--no-session",
      "--offline",
      "--no-approve",
      "--no-extensions",
      "--no-skills",
      "--no-prompt-templates",
      "--no-context-files",
      "--agent-dir",
      agentDir,
      "-e",
      extensionEntryPath,
    ],
    {
      cwd,
      env: { ...process.env, PI_OFFLINE: "1", PI_CODING_AGENT_DIR: agentDir },
      stdio: ["pipe", "pipe", "pipe"],
    },
  );

  let buf = "";
  let stderr = "";
  const records = [];
  const listeners = new Set();

  child.stdout.setEncoding("utf8");
  child.stdout.on("data", (chunk) => {
    buf += chunk;
    let nl = buf.indexOf("\n");
    while (nl !== -1) {
      const rawLine = buf.slice(0, nl).replace(/\r$/, "");
      buf = buf.slice(nl + 1);
      if (rawLine.length > 0) {
        const rec = JSON.parse(rawLine);
        records.push(rec);
        for (const fn of [...listeners]) fn(rec);
      }
      nl = buf.indexOf("\n");
    }
  });
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk) => {
    stderr += chunk;
  });

  function send(obj) {
    child.stdin.write(`${JSON.stringify(obj)}\n`);
  }

  function waitFor(predicate, timeoutMs = 8_000) {
    for (const existing of records) {
      if (predicate(existing)) return Promise.resolve(existing);
    }
    return new Promise((resolveWait, rejectWait) => {
      const timer = setTimeout(() => {
        listeners.delete(onRec);
        rejectWait(new Error(`Timed out waiting for pi RPC record. stderr=${stderr} records=${JSON.stringify(records)}`));
      }, timeoutMs);
      function onRec(rec) {
        if (predicate(rec)) {
          clearTimeout(timer);
          listeners.delete(onRec);
          resolveWait(rec);
        }
      }
      listeners.add(onRec);
    });
  }

  async function close() {
    if (child.exitCode !== null || child.signalCode !== null) return;
    child.stdin.end();
    await new Promise((resolveExit) => {
      const killTimer = setTimeout(() => child.kill("SIGKILL"), 2_000);
      child.once("close", () => {
        clearTimeout(killTimer);
        resolveExit();
      });
    });
  }

  return { child, records, getStderr: () => stderr, send, waitFor, onRecord: (fn) => listeners.add(fn), close };
}

function buildResponsesSse(events) {
  return events.map((ev) => `event: ${ev.type}\ndata: ${JSON.stringify(ev)}\n\n`).join("");
}

test("real pi v1.8.0 RPC smoke + end-to-end proxy bearer token, recall, bridged tool, and secret isolation", async (t) => {
  const piBin = resolveRealPiBinary();
  if (!piBin) {
    t.skip("Real pi v1.8.0 binary not unpacked locally; skipping live binary smoke test");
    return;
  }

  const scratchRoot = await mkdtemp(path.join(os.tmpdir(), "noexp-pi-live-"));
  const agentDir = path.join(scratchRoot, "agent");
  const workspaceDir = path.join(scratchRoot, "workspace");
  mkdirSync(agentDir, { recursive: true });
  mkdirSync(workspaceDir, { recursive: true });

  const secretPath = path.join(scratchRoot, ".noexp_secret");
  writeFileSync(secretPath, "LIVE_GW_SECRET_DO_NOT_LEAK\n", { mode: 0o600 });
  symlinkSync(secretPath, path.join(workspaceDir, "leak_link.txt"));

  const capturedRequests = [];
  let gatewayTurn = 0;

  const gatewayServer = http.createServer((req, res) => {
    let rawBody = "";
    req.setEncoding("utf8");
    req.on("data", (chunk) => {
      rawBody += chunk;
    });
    req.on("end", () => {
      const parsedBody = rawBody ? JSON.parse(rawBody) : {};
      capturedRequests.push({ headers: req.headers, url: req.url, body: parsedBody });
      if (req.headers.authorization !== "Bearer live_run_token_7788") {
        res.writeHead(401, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: { type: "invalid_request_error", message: "missing bearer token" } }));
        return;
      }

      gatewayTurn += 1;
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", connection: "close" });

      if (gatewayTurn === 1) {
        const callRemember = {
          type: "function_call",
          id: "fc_1",
          call_id: "call_rem_1",
          name: "remember",
          arguments: JSON.stringify({ content: "Prefer concise diffs", room: "prefs" }),
          status: "completed",
        };
        const callForbiddenRead = {
          type: "function_call",
          id: "fc_2",
          call_id: "call_sec_2",
          name: "read",
          arguments: JSON.stringify({ path: "leak_link.txt" }),
          status: "completed",
        };
        const respObj = {
          id: "resp_1",
          object: "response",
          created_at: Math.floor(Date.now() / 1000),
          status: "completed",
          model: "gpt-5.4",
          output: [callRemember, callForbiddenRead],
          usage: { input_tokens: 20, output_tokens: 10, total_tokens: 30 },
        };
        res.end(
          buildResponsesSse([
            { type: "response.created", response: { ...respObj, status: "in_progress", output: [] } },
            { type: "response.output_item.added", output_index: 0, item: { ...callRemember, arguments: "", status: "in_progress" } },
            { type: "response.function_call_arguments.done", item_id: "fc_1", output_index: 0, arguments: callRemember.arguments },
            { type: "response.output_item.done", output_index: 0, item: callRemember },
            { type: "response.output_item.added", output_index: 1, item: { ...callForbiddenRead, arguments: "", status: "in_progress" } },
            { type: "response.function_call_arguments.done", item_id: "fc_2", output_index: 1, arguments: callForbiddenRead.arguments },
            { type: "response.output_item.done", output_index: 1, item: callForbiddenRead },
            { type: "response.completed", response: respObj },
          ]),
        );
        return;
      }

      const msgItem = {
        type: "message",
        id: "msg_2",
        status: "completed",
        role: "assistant",
        content: [{ type: "output_text", text: "Verified live bridge.", annotations: [] }],
      };
      const respObj2 = {
        id: "resp_2",
        object: "response",
        created_at: Math.floor(Date.now() / 1000),
        status: "completed",
        model: "gpt-5.4",
        output: [msgItem],
        usage: { input_tokens: 30, output_tokens: 6, total_tokens: 36 },
      };
      res.end(
        buildResponsesSse([
          { type: "response.created", response: { ...respObj2, status: "in_progress", output: [] } },
          { type: "response.output_item.added", output_index: 0, item: { ...msgItem, content: [], status: "in_progress" } },
          { type: "response.content_part.added", item_id: "msg_2", output_index: 0, content_index: 0, part: { type: "output_text", text: "", annotations: [] } },
          { type: "response.output_text.delta", item_id: "msg_2", output_index: 0, content_index: 0, delta: "Verified live bridge." },
          { type: "response.output_text.done", item_id: "msg_2", output_index: 0, content_index: 0, text: "Verified live bridge." },
          { type: "response.content_part.done", item_id: "msg_2", output_index: 0, content_index: 0, part: msgItem.content[0] },
          { type: "response.output_item.done", output_index: 0, item: msgItem },
          { type: "response.completed", response: respObj2 },
        ]),
      );
    });
  });

  await new Promise((resolveListen) => gatewayServer.listen(0, "127.0.0.1", resolveListen));
  const address = gatewayServer.address();
  const port = typeof address === "object" && address ? address.port : 0;

  writeFileSync(
    path.join(agentDir, "models.json"),
    JSON.stringify({
      providers: {
        "noexp-proxy": {
          baseUrl: `http://127.0.0.1:${port}/v1`,
          api: "openai-responses",
          apiKey: "placeholder-never-sent",
          models: [{ id: "gpt-5.4", name: "GPT-5.4", input: ["text", "image"], contextWindow: 128000, maxTokens: 4096 }],
        },
      },
    }),
  );

  let rpc = null;
  try {
    rpc = spawnPiRpc(piBin, workspaceDir, agentDir);
    let issueLiveToken = true;

    rpc.onRecord((rec) => {
      if (rec.type !== "extension_ui_request" || rec.method !== "editor") return;
      const payload = rec.prefill ? JSON.parse(rec.prefill) : {};
      if (rec.title === BRIDGE_TITLES.getProxyToken) {
        if (issueLiveToken) {
          rpc.send({ type: "extension_ui_response", id: rec.id, value: JSON.stringify({ token: "live_run_token_7788" }) });
        } else {
          rpc.send({ type: "extension_ui_response", id: rec.id, cancelled: true });
        }
      } else if (rec.title === BRIDGE_TITLES.recallContext) {
        rpc.send({ type: "extension_ui_response", id: rec.id, value: JSON.stringify({ text: "Palace note: strict types" }) });
      } else if (rec.title === BRIDGE_TITLES.beforeToolCall) {
        if (payload.kind === "user_bash") {
          rpc.send({
            type: "extension_ui_response",
            id: rec.id,
            value: JSON.stringify({ allow: false, reason: "Plan mode blocks user_bash" }),
          });
        } else {
          rpc.send({ type: "extension_ui_response", id: rec.id, value: JSON.stringify({ allow: true }) });
        }
      } else if (rec.title === BRIDGE_TITLES.execTool) {
        rpc.send({
          type: "extension_ui_response",
          id: rec.id,
          value: JSON.stringify({
            content: [{ type: "text", text: `saved:${payload.toolName}:${payload.params.room}` }],
            details: { id: "mem_live_1" },
          }),
        });
      }
    });

    // 1. Clean startup & model selection with zero extension_error
    rpc.send({ id: "s1", type: "get_state" });
    const stateResp = await rpc.waitFor((r) => r.id === "s1" && r.type === "response");
    assert.equal(stateResp.success, true);

    rpc.send({ id: "m1", type: "set_model", provider: "noexp-proxy", modelId: "gpt-5.4" });
    const modelResp = await rpc.waitFor((r) => r.id === "m1" && r.type === "response");
    assert.equal(modelResp.success, true);

    // 2. Direct RPC bash against secret path & Plan block never executes local command
    const markerFile = path.join(workspaceDir, "never_created.txt");
    rpc.send({ id: "b1", type: "bash", command: `cat '${secretPath}' && touch '${markerFile}'` });
    const bashSecretResp = await rpc.waitFor((r) => r.id === "b1" && r.type === "response");
    assert.equal(bashSecretResp.data.exitCode, 126);
    assert.ok(!bashSecretResp.data.output.includes("LIVE_GW_SECRET_DO_NOT_LEAK"));
    assert.equal(existsSync(markerFile), false);

    rpc.send({ id: "b2", type: "bash", command: `touch '${markerFile}'` });
    const bashPlanResp = await rpc.waitFor((r) => r.id === "b2" && r.type === "response");
    assert.equal(bashPlanResp.data.exitCode, 126);
    assert.match(bashPlanResp.data.output, /Plan mode blocks user_bash/);
    assert.equal(existsSync(markerFile), false);

    // 3. Full live prompt -> token -> recall -> bridged remember + blocked symlink read -> agent_settled
    rpc.send({ id: "p1", type: "prompt", message: "Remember preference and inspect leak_link.txt" });
    const promptResp = await rpc.waitFor((r) => r.id === "p1" && r.type === "response");
    assert.equal(promptResp.success, true);
    await rpc.waitFor((r) => r.type === "agent_settled");

    assert.equal(capturedRequests.length, 2);
    assert.equal(capturedRequests[0].headers.authorization, "Bearer live_run_token_7788");
    const declaredToolNames = (capturedRequests[0].body.tools ?? []).map((tool) => tool.name);
    for (const expectedTool of BRIDGED_TOOL_NAMES) {
      assert.ok(declaredToolNames.includes(expectedTool), `missing tool ${expectedTool} in provider request`);
    }
    const req1Serialized = JSON.stringify(capturedRequests[0].body);
    assert.ok(req1Serialized.includes("Palace note: strict types"));

    const req2Serialized = JSON.stringify(capturedRequests[1].body);
    assert.ok(req2Serialized.includes("saved:remember:prefs"));
    assert.ok(!req2Serialized.includes("LIVE_GW_SECRET_DO_NOT_LEAK"));

    const extErrorsBeforeWipeTest = rpc.records.filter((r) => r.type === "extension_error");
    assert.deepEqual(extErrorsBeforeWipeTest, []);

    // 4. After agent_settled wiped closure token, next run with cancelled token handshake never sends old token
    issueLiveToken = false;
    rpc.records.length = 0;
    rpc.send({ id: "p2", type: "prompt", message: "Second run without token" });
    await rpc.waitFor((r) => r.type === "agent_settled");
    if (capturedRequests.length > 2) {
      assert.notEqual(capturedRequests[2].headers.authorization, "Bearer live_run_token_7788");
      assert.notEqual(capturedRequests[2].headers.authorization, "Bearer placeholder-never-sent");
    }
  } finally {
    if (rpc) await rpc.close();
    await new Promise((resolveClose) => gatewayServer.close(resolveClose));
    await rm(scratchRoot, { recursive: true, force: true });
  }
});

test("startUdsLoopbackRelay bridges loopback HTTP/SSE transparently to Unix domain socket (#132 #1b)", async () => {
  if (process.platform === "win32") return;
  const sockDir = await mkdtemp(path.join("/tmp", "nxp-uds-"));
  const sockPath = path.join(sockDir, "p.sock");
  let seenHost = "";
  let seenAuth = "";
  const udsServer = http.createServer((req, res) => {
    seenHost = req.headers.host ?? "";
    seenAuth = req.headers.authorization ?? "";
    res.writeHead(200, { "content-type": "text/event-stream; charset=utf-8" });
    res.write('data: {"type":"response.output_text.delta","delta":"uds-ok"}\n\n');
    res.end('data: [DONE]\n\n');
  });
  await new Promise((resolveListen) => udsServer.listen(sockPath, resolveListen));
  const relay = await startUdsLoopbackRelay(sockPath, 0);
  try {
    const resp = await fetch(`http://127.0.0.1:${relay.port}/v1/responses`, {
      method: "POST",
      headers: { Authorization: "Bearer rt_uds_123", "Content-Type": "application/json" },
      body: JSON.stringify({ model: "gpt-5.4", input: "ping" }),
    });
    assert.equal(resp.status, 200);
    const text = await resp.text();
    assert.ok(text.includes("uds-ok"), text);
    assert.equal(seenHost, `127.0.0.1:${relay.port}`);
    assert.equal(seenAuth, "Bearer rt_uds_123");
  } finally {
    await relay.close();
    await new Promise((resolveClose) => udsServer.close(resolveClose));
    await rm(sockDir, { recursive: true, force: true });
  }
});

test("delegate tool forwards child usage to pi.appendUsage when host supports v1.8.0 usage ledger", async () => {
  const appended = [];
  const tools = new Map();
  const ext = createNoexpPiExtension({ toolExecTimeoutMs: 100 });
  ext({
    on() {},
    registerTool(def) {
      tools.set(def.name, def);
    },
    appendUsage(entry) {
      appended.push(entry);
    },
  });
  const delegateDef = tools.get("delegate");
  assert.ok(delegateDef, "delegate tool registered");
  const bridge = createBridgeContext(async () =>
    JSON.stringify({
      content: [{ type: "text", text: "{\"status\":\"completed\",\"summary\":\"ok\"}" }],
      details: { status: "completed" },
      usage: { model: "gpt-5.4", inputTokens: 1200, outputTokens: 340, cachedTokens: 800 },
    }),
  );
  const res = await delegateDef.execute("call-del-usage", { task: "Check usage", role: "researcher" }, undefined, undefined, bridge.ctx);
  assert.equal(res.isError, undefined);
  assert.equal(appended.length, 1);
  assert.deepEqual(appended[0], {
    provider: "noexp",
    model: "gpt-5.4",
    input: 1200,
    output: 340,
    cacheRead: 800,
    cacheWrite: 0,
    cost: 0,
  });
});
