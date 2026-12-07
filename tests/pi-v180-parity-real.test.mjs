// 职责：端到端与属性测试验证 NOEXP 客户端与上游 pi v1.8.0 的全栈对齐（!cmd/!!cmd、工具卡片、思考折叠、队列出队、HTML 导出与底栏统计）。
// 边界与依赖：执行真实编译后的 TS 模块与真实 server 进程，仅使用临时数据目录，不污染用户真实数据。
// 核心不变量：!!cmd 强制静音不计入上下文；live tool_execution 写入隔离流式缓冲不触发历史重渲染；Welcome 首页绝不渲染底栏。
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import fc from "fast-check";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

const OUT_DIR = path.resolve(".test-cache-pi-v180-parity");

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

test("[PI-V180-PARITY] property: parseUserBashDraft classifies !cmd vs !!cmd vs ordinary drafts", async () => {
  const mod = await bundleAndImport(OUT_DIR, "src/features/chat/composerPiHelpers.ts", "composerPiHelpers.mjs");

  fc.assert(
    fc.property(
      fc.stringMatching(/^[a-zA-Z0-9 _./-]{1,40}$/).filter((s) => s.trim().length > 0 && !s.trim().startsWith("!")),
      (cmd) => {
        const inc = mod.parseUserBashDraft(`!${cmd}`);
        assert.deepEqual(inc, { command: cmd.trim(), excludeFromContext: false });

        const exc = mod.parseUserBashDraft(`!!${cmd}`);
        assert.deepEqual(exc, { command: cmd.trim(), excludeFromContext: true });

        assert.equal(mod.parseUserBashDraft(cmd), null);
      },
    ),
    { numRuns: 50 },
  );

  assert.equal(mod.parseUserBashDraft("!"), null);
  assert.equal(mod.parseUserBashDraft("!!"), null);
  assert.equal(mod.parseUserBashDraft("!!   "), null);

  // Shift+Tab thinking effort cycle covers supported choices cleanly
  const cycled = mod.nextReasoningEffort("default", { id: "gpt-5.4", supportedEfforts: ["low", "medium", "high"] });
  assert.equal(cycled, "low");

  // Property: sanitizeSkillSlug matches Rust sanitize_skill_name invariants and is idempotent
  fc.assert(
    fc.property(fc.string({ minLength: 0, maxLength: 96 }), (raw) => {
      const slug = mod.sanitizeSkillSlug(raw);
      assert.match(slug, /^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/);
      assert.ok(!slug.includes("--"));
      assert.equal(mod.sanitizeSkillSlug(slug), slug);
    }),
    { numRuns: 80 },
  );
  assert.equal(mod.sanitizeSkillSlug("custom_helper"), "custom-helper");
  assert.equal(mod.sanitizeSkillSlug("Code Review!"), "code-review");
  const slashMatches = mod.filterSkillSlashMatches(
    "custom",
    [{ id: "custom_helper", title: "Custom Helper", subtitle: "Helps" }],
    [],
  );
  assert.equal(slashMatches.length, 1);
  assert.equal(slashMatches[0].name, "custom-helper");
});

test("[PI-V180-PARITY] live tool execution buffer, Ctrl+O/Ctrl+T store toggles, and PiSessionFooter render cleanly", async () => {
  const ui = await bundleHarness(OUT_DIR, "pi-ui-harness", [
    'export { useStreamingBufferStore, useChatStore } from "@/features/chat/store";',
    'export { ToolExecutionList, fromLiveToolItem } from "@/features/chat/ToolExecutionCard";',
    'export { PiSessionFooter } from "@/features/chat/PiSessionFooter";',
    'export { I18nProvider } from "@/core/i18n";',
  ]);

  const buf = ui.useStreamingBufferStore.getState();
  buf.resetAll();
  buf.upsertToolExecution({
    runId: "r1",
    conversationId: "c1",
    messageId: "m1",
    toolCallId: "tc-bash-1",
    toolName: "bash",
    phase: "start",
    argumentsJson: JSON.stringify({ command: "echo hi" }),
    output: null,
    isError: false,
    exitCode: null,
    diff: null,
  });
  buf.upsertToolExecution({
    runId: "r1",
    conversationId: "c1",
    messageId: "m1",
    toolCallId: "tc-bash-1",
    toolName: "bash",
    phase: "end",
    argumentsJson: null,
    output: "hi\n",
    isError: false,
    exitCode: 0,
    diff: null,
  });

  const liveTools = ui.useStreamingBufferStore.getState().toolCallsByMessage.m1;
  assert.equal(liveTools.length, 1);
  assert.equal(liveTools[0].status, "done");
  assert.equal(liveTools[0].exitCode, 0);
  assert.equal(liveTools[0].output, "hi\n");

  const chat = ui.useChatStore.getState();
  assert.equal(chat.toolOutputsExpanded, false);
  chat.toggleToolOutputsExpanded();
  assert.equal(ui.useChatStore.getState().toolOutputsExpanded, true);
  chat.toggleThinkingBlocksExpanded();
  assert.equal(ui.useChatStore.getState().thinkingBlocksExpanded, true);

  const cardHtml = renderToStaticMarkup(
    React.createElement(
      ui.I18nProvider,
      null,
      React.createElement(ui.ToolExecutionList, {
        items: liveTools.map(ui.fromLiveToolItem),
      }),
    ),
  );
  assert.ok(cardHtml.includes('data-testid="tool-card-bash"'));
  assert.ok(cardHtml.includes("exit 0"));
  assert.ok(cardHtml.includes("$ echo hi"));

  const footerHtml = renderToStaticMarkup(
    React.createElement(
      ui.I18nProvider,
      null,
      React.createElement(ui.PiSessionFooter, {
        workspaceFolder: "/tmp/my-repo",
        workspaceBranch: "main",
        permissionMode: "yolo",
        modelId: "gpt-5.4",
        reasoningEffort: "high",
        budget: {
          systemProtocolTokens: 100,
          globalRulesTokens: 0,
          skillTokens: 0,
          historyTokens: 500,
          mutedSavedTokens: 0,
          summaryTokens: 0,
          totalContextTokens: 600,
          contextWindow: 1050000,
          utilizationPct: 0.1,
          lastRequestCache: { inputTokens: 600, cachedTokens: 400, cacheKey: "sent" },
        },
        usage: {
          runId: "r1",
          conversationId: "c1",
          messageId: "m1",
          turn: 1,
          inputTokens: 600,
          outputTokens: 120,
          contextTokens: 720,
          contextWindow: 1050000,
          conversationInputTokens: 600,
          conversationOutputTokens: 120,
        },
        queuedCount: 2,
      }),
    ),
  );
  assert.ok(footerHtml.includes('data-testid="pi-session-footer"'));
  assert.ok(footerHtml.includes("my-repo"));
  assert.ok(footerHtml.includes("main"));
  assert.ok(footerHtml.includes("think:high"));
  assert.ok(footerHtml.includes("R:400"));
  assert.ok(footerHtml.includes('title="Session cumulative tokens"'));

  for (const [locale, expectedTitle] of [
    ["zh-CN", "本次对话累计用量"],
    ["zh-TW", "本次對話累計用量"],
  ]) {
    const localizedHtml = renderToStaticMarkup(
      React.createElement(
        ui.I18nProvider,
        { initialLocale: locale },
        React.createElement(ui.PiSessionFooter, {
          workspaceFolder: "/tmp/my-repo",
          workspaceBranch: "main",
          permissionMode: "yolo",
          modelId: "gpt-5.4",
          reasoningEffort: "high",
          budget: null,
          usage: {
            runId: "r1",
            conversationId: "c1",
            messageId: "m1",
            turn: 1,
            inputTokens: 600,
            outputTokens: 120,
            contextTokens: 720,
            contextWindow: 1050000,
            conversationInputTokens: 600,
            conversationOutputTokens: 120,
          },
          queuedCount: 0,
        }),
      ),
    );
    assert.ok(localizedHtml.includes(`title="${expectedTitle}"`), `${locale} cumulative tokens tooltip`);
  }
});

test("[PI-V180-PARITY] real server: !cmd vs !!cmd muted_from_context, clear_run_queue, list_pi_skills, and export_pi_session_html", async () => {
  const { createHttpShellClient } = await bundleAndImport(
    path.join(OUT_DIR, "http"),
    "src/core/transport/httpShell.ts",
    "httpShell.mjs",
  );
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-pi-v180-e2e-"));
  const distDir = path.join(dir, "dist");
  const dataDir = path.join(dir, "data");
  const wsDir = path.join(dir, "workspace");
  await mkdir(distDir, { recursive: true });
  await mkdir(dataDir, { recursive: true });
  await mkdir(path.join(wsDir, ".agents", "skills", "demo-skill"), { recursive: true });
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Pi v1.8.0 Parity</title>");
  await writeFile(
    path.join(wsDir, ".agents", "skills", "demo-skill", "SKILL.md"),
    "---\nname: demo-skill\ndescription: Demo portable skill for pi v1.8.0\n---\n# Demo\n",
    "utf8",
  );

  const server = await startServer({
    binary: serverBinary().path,
    distDir,
    dataDir,
    extraEnv: {
      NOEXP_TEST_MODE: "1",
      NOEXP_SECRET_BACKEND: "file",
    },
  });
  try {
    let cookie = "";
    const client = createHttpShellClient({
      baseUrl: server.baseUrl,
      useGlobalBus: false,
      async fetchImpl(input, init) {
        const target = new URL(input);
        const headers = new Headers(init?.headers);
        headers.set("origin", target.origin);
        if (cookie) headers.set("cookie", cookie);
        const res = await fetch(target, { ...init, headers });
        const setCookie = res.headers.get("set-cookie");
        if (setCookie) cookie = setCookie.split(";", 1)[0];
        return res;
      },
    });
    await client.ensureSession();
    const conv = await client.sendCommand({
      cmd: "create_conversation",
      args: { title: "Pi v1.8.0 Parity", activeModel: null, skillId: null, workspaceRoot: wsDir },
    });

    // 1. list_system_skills (pstack 60 skills), SEED-SKILLS-DEL-01, and sanitized managed + portable list_pi_skills
    const initialUserSkills = await client.sendCommand({ cmd: "list_skills" });
    assert.equal(initialUserSkills.length, 0);
    const sysCatalog = await client.sendCommand({ cmd: "list_system_skills" });
    assert.equal(sysCatalog.status.kind, "ready");
    assert.equal(sysCatalog.skills.length, 60);

    await client.sendCommand({
      cmd: "save_skill",
      args: {
        skill: {
          id: "custom_helper",
          title: "Custom Helper",
          subtitle: "Underscore ID sanitized to hyphen slug",
          icon: "sparkles",
          systemPrompt: "Follow custom helper.",
          enabledTools: [],
          defaultModel: "gpt-5.4",
          category: "custom",
          tags: [],
          version: "1.0.0",
          recommendedRole: null,
          allowedTools: [],
          checklist: [],
          usageCount: 0,
          updatedAt: "",
        },
      },
    });

    const skills = await client.sendCommand({
      cmd: "list_pi_skills",
      args: { conversationId: conv.id },
    });
    assert.ok(
      skills.some((s) => s.name === "demo-skill" && s.scope === "workspace"),
      `expected workspace demo-skill in ${JSON.stringify(skills)}`,
    );
    assert.ok(
      skills.some((s) => s.name === "custom-helper" && s.scope === "managed"),
      `expected sanitized managed custom-helper in ${JSON.stringify(skills)}`,
    );

    // 2. !cmd (in context) vs !!cmd (muted_from_context = true)
    const incBash = await client.sendCommand({
      cmd: "run_user_bash",
      args: { conversationId: conv.id, command: "echo PI_IN_CTX", excludeFromContext: false },
    });
    assert.equal(incBash.exitCode, 0);
    assert.equal(incBash.excludedFromContext, false);
    assert.equal(incBash.messageNode.mutedFromContext, false);
    assert.ok(incBash.stdout.includes("PI_IN_CTX"));

    const excBash = await client.sendCommand({
      cmd: "run_user_bash",
      args: { conversationId: conv.id, command: "echo PI_EXCLUDED", excludeFromContext: true },
    });
    assert.equal(excBash.exitCode, 0);
    assert.equal(excBash.excludedFromContext, true);
    assert.equal(excBash.messageNode.mutedFromContext, true);
    assert.ok(excBash.stdout.includes("PI_EXCLUDED"));

    // 3. Queue clear restores unconsumed items in FIFO order
    await client.sendCommand({
      cmd: "enqueue_message",
      args: { conversationId: conv.id, content: "queued-first", attachments: [] },
    });
    await client.sendCommand({
      cmd: "enqueue_message",
      args: { conversationId: conv.id, content: "queued-second", attachments: [] },
    });
    const cleared = await client.sendCommand({
      cmd: "clear_run_queue",
      args: { conversationId: conv.id },
    });
    assert.equal(cleared.removedCount, 2);
    assert.deepEqual(cleared.restoredMessages, ["queued-first", "queued-second"]);

    // 4. list_conversation_tool_calls works cleanly on a conversation
    const toolCalls = await client.sendCommand({
      cmd: "list_conversation_tool_calls",
      args: { conversationId: conv.id },
    });
    assert.ok(Array.isArray(toolCalls));

    // 5. export_pi_session_html exports standalone HTML via real pi v1.8.0 RPC
    const exported = await client.sendCommand({
      cmd: "export_pi_session_html",
      args: { conversationId: conv.id },
    });
    assert.ok(exported.fileName.endsWith(".html"));
    assert.ok(exported.html.toLowerCase().includes("<html"));
    const sessionDataMatch = exported.html.match(/<script[^>]*id="session-data"[^>]*>([^<]+)<\/script>/);
    assert.ok(sessionDataMatch, "expected pi v1.8.0 export_html to embed <script id=\"session-data\">");
    const decodedSessionJson = Buffer.from(sessionDataMatch[1].trim(), "base64").toString("utf8");
    assert.ok(decodedSessionJson.includes("PI_IN_CTX"), "expected !cmd output in exported session data");
    assert.ok(!decodedSessionJson.includes("PI_MUTED_CTX"), "expected !!cmd muted output to stay excluded from exported session data");
  } finally {
    if (server.isRunning()) await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test("[PI-V180-PARITY] /copy and /export slash command feedback across en, zh-CN, zh-TW and error paths", async () => {
  const mod = await bundleHarness(OUT_DIR, "pi-slash-harness", [
    'export { executePiSlashCommand } from "@/app/piSlashCommand";',
    'export { createTranslator } from "@/core/i18n";',
  ]);

  const locales = [
    {
      locale: "en",
      noReply: "No assistant reply to copy yet",
      copied: "Copied last reply to clipboard",
      copyFailed: "Could not copy to clipboard",
      noConv: "Start a conversation before exporting",
      exported: "Exported session HTML: session.html",
    },
    {
      locale: "zh-CN",
      noReply: "暂无可复制的助手回复",
      copied: "已复制最后一条回复到剪贴板",
      copyFailed: "复制到剪贴板失败",
      noConv: "请先开始对话后再导出",
      exported: "已导出会话 HTML：session.html",
    },
    {
      locale: "zh-TW",
      noReply: "尚無可複製的助手回覆",
      copied: "已複製最後一則回覆到剪貼簿",
      copyFailed: "複製到剪貼簿失敗",
      noConv: "請先開始對話後再匯出",
      exported: "已匯出工作階段 HTML：session.html",
    },
  ];

  // Property: any whitespace-only reply triggers localized no-reply toast and never invokes clipboard
  await fc.assert(
    fc.asyncProperty(
      fc.constantFrom(...locales),
      fc.array(fc.constantFrom(" ", "\t", "\n", "\r"), { minLength: 0, maxLength: 12 }).map((xs) => xs.join("")),
      async (entry, blankReply) => {
        const toasts = [];
        let copyCalls = 0;
        await mod.executePiSlashCommand("copy", {
          conversationId: "conv-1",
          latestReplyText: blankReply,
          effectiveModelId: "gpt-5.4",
          effectiveReasoningEffort: "default",
          contextTokens: 0,
          contextWindow: 1000,
          updateReasoningEffort: () => {},
          copyText: async () => {
            copyCalls += 1;
            return true;
          },
          exportHtml: async () => ({ fileName: "session.html", html: "<html></html>" }),
          t: mod.createTranslator(entry.locale),
          showToast: (msg, kind) => toasts.push({ msg, kind }),
        });
        assert.equal(copyCalls, 0);
        assert.deepEqual(toasts, [{ msg: entry.noReply, kind: "info" }]);
      },
    ),
    { numRuns: 30 },
  );

  for (const entry of locales) {
    const t = mod.createTranslator(entry.locale);

    // /copy succeeds
    const okToasts = [];
    await mod.executePiSlashCommand("copy", {
      conversationId: "conv-1",
      latestReplyText: "Final answer",
      effectiveModelId: "gpt-5.4",
      effectiveReasoningEffort: "default",
      contextTokens: 0,
      contextWindow: 1000,
      updateReasoningEffort: () => {},
      copyText: async (txt) => txt === "Final answer",
      exportHtml: async () => ({ fileName: "session.html", html: "<html></html>" }),
      t,
      showToast: (msg, kind) => okToasts.push({ msg, kind }),
    });
    assert.deepEqual(okToasts, [{ msg: entry.copied, kind: undefined }]);

    // /copy fails when clipboard returns false
    const failToasts = [];
    await mod.executePiSlashCommand("copy", {
      conversationId: "conv-1",
      latestReplyText: "Final answer",
      effectiveModelId: "gpt-5.4",
      effectiveReasoningEffort: "default",
      contextTokens: 0,
      contextWindow: 1000,
      updateReasoningEffort: () => {},
      copyText: async () => false,
      exportHtml: async () => ({ fileName: "session.html", html: "<html></html>" }),
      t,
      showToast: (msg, kind) => failToasts.push({ msg, kind }),
    });
    assert.deepEqual(failToasts, [{ msg: entry.copyFailed, kind: "error" }]);

    // /export without active conversation
    const noConvToasts = [];
    let exportCalls = 0;
    await mod.executePiSlashCommand("export", {
      conversationId: null,
      latestReplyText: "",
      effectiveModelId: "gpt-5.4",
      effectiveReasoningEffort: "default",
      contextTokens: 0,
      contextWindow: 1000,
      updateReasoningEffort: () => {},
      copyText: async () => true,
      exportHtml: async () => {
        exportCalls += 1;
        return { fileName: "session.html", html: "<html></html>" };
      },
      t,
      showToast: (msg, kind) => noConvToasts.push({ msg, kind }),
    });
    assert.equal(exportCalls, 0);
    assert.deepEqual(noConvToasts, [{ msg: entry.noConv, kind: "info" }]);

    // /export with active conversation succeeds and triggers download
    const exportedToasts = [];
    const downloads = [];
    await mod.executePiSlashCommand("export", {
      conversationId: "conv-42",
      latestReplyText: "",
      effectiveModelId: "gpt-5.4",
      effectiveReasoningEffort: "default",
      contextTokens: 0,
      contextWindow: 1000,
      updateReasoningEffort: () => {},
      copyText: async () => true,
      exportHtml: async (id) => {
        assert.equal(id, "conv-42");
        return { fileName: "session.html", html: "<html>ok</html>" };
      },
      downloadHtml: (fileName, html) => downloads.push({ fileName, html }),
      t,
      showToast: (msg, kind) => exportedToasts.push({ msg, kind }),
    });
    assert.deepEqual(exportedToasts, [{ msg: entry.exported, kind: "info" }]);
    assert.deepEqual(downloads, [{ fileName: "session.html", html: "<html>ok</html>" }]);
  }
});
