import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-goal-p1-errors");

test("PE10-WORKFLOW-ERROR-01 a rejected plan revision explains how to retain edits in all three languages", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "workflow-errors.mjs");
  const { createTranslator } = await loadTsModule("src/core/i18n/index.ts", "workflow-i18n.mjs");
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = createTranslator(locale);
    const view = describeAppError({ code: "WFL-013", class: "user_fixable", message: "Revision conflict", detail: "Revision conflict", causes: [] }, t);
    assert.equal(view.summary, t("wf.draftConflict"));
    assert.equal(view.nextStep, t("wf.loadLatest"));
    assert.equal(view.action, undefined);
    assert.ok(view.diagnosticText.includes("WFL-013"));
  }
});

test("BENCH-100-WS-01 successful transport fallback has localized continuation guidance", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "fallback-errors.mjs");
  const { createTranslator } = await loadTsModule("src/core/i18n/index.ts", "fallback-i18n.mjs");
  for (const [locale, expected] of [
    ["en", "The connection switched to HTTP streaming. Your response will continue."],
    ["zh-CN", "连接已切换为 HTTP 流式传输，回答将继续生成。"],
    ["zh-TW", "連線已切換為 HTTP 串流傳輸，回答將繼續產生。"],
  ]) {
    const view = describeAppError({ code: "NET-015", class: "user_fixable", message: "fallback detail", detail: "fallback detail", causes: [] }, createTranslator(locale));
    assert.equal(view.summary, expected);
    assert.equal(view.action, undefined);
    assert.ok(view.diagnosticText.includes("fallback detail"));
  }
});

async function loadTsModule(entryRelPath, outFileName) {
  return bundleAndImport(outDir, entryRelPath, outFileName);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[SIDE-01] oversized reference errors use the shared localized recovery message", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "side-errors.mjs");
  const calls = [];
  const view = describeAppError({ code: "CTX-012", class: "user_fixable",
    message: "Side chat reference exceeds the context window", detail: "estimated tokens: 140000", causes: [] },
  (key) => { calls.push(key); return key; });
  assert.equal(view.summary, "error.sideContext.summary");
  assert.equal(view.nextStep, "error.sideContext.next");
  assert.deepEqual(calls, ["error.sideContext.summary", "error.sideContext.next"]);
  assert.ok(view.diagnosticText.includes("140000"));
});

test("[CTX-OVF-01] context overflow codes show their own localized explanation, not the generic network one", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "overflow-errors.mjs");
  const { en } = await loadTsModule("src/core/i18n/en.ts", "overflow-i18n-en.mjs");
  const t = (key) => en[key] ?? key;
  const cases = [
    ["NET-018", "user_fixable", "contextOverflow"],
    ["CTX-019", "transient", "contextOverflowRetry"],
    ["CTX-020", "user_fixable", "contextOverflowFailed"],
    ["CTX-021", "transient", "contextSilentOverflow"],
    ["CTX-022", "transient", "runItemNotSaved"],
    ["CTX-023", "transient", "runItemsLeftOut"],
    ["CTX-024", "transient", "compactionSummaryRefused"],
  ];
  for (const [code, cls, key] of cases) {
    const view = describeAppError({ code, class: cls, message: `[${code}] gateway words`, detail: "gateway words", causes: [] }, t);
    assert.equal(view.summary, en[`error.${key}.summary`], code);
    assert.equal(view.nextStep, en[`error.${key}.next`], code);
    assert.ok(view.diagnosticText.includes("gateway words"), code);
  }
  const network = describeAppError({ code: "NET-001", class: "transient", message: "Gateway returned HTTP 503", detail: "", causes: [] }, t);
  assert.equal(network.summary, en["error.net.summary"]);
});

test("[CTX-CACHE-01] a refused prompt cache key says the request was resent without it", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "cache-key-errors.mjs");
  const { en } = await loadTsModule("src/core/i18n/en.ts", "cache-key-i18n-en.mjs");
  const t = (key) => en[key] ?? key;
  const view = describeAppError({ code: "NET-024", class: "transient", message: "[NET-024] The gateway does not support a prompt cache key.", detail: "", causes: [] }, t);
  assert.equal(view.summary, en["error.cacheKeyRejected.summary"]);
  assert.equal(view.nextStep, en["error.cacheKeyRejected.next"]);
});

test("[Goal-1B] parseAppError preserves sourceFile:sourceLine and modulePath across Tauri, HTTP, JSON, and Windows paths", async () => {
  const { parseAppError, describeAppError, buildFeedbackPrefill } =
    await loadTsModule("src/core/errors/index.ts", "errors.mjs");
  const { en } = await loadTsModule("src/core/i18n/en.ts", "i18nEn.mjs");
  const t = (key) => en[key] ?? key;

  // 1. Structured AppErrorPayload (Tauri & HTTP shell) with Windows backslashes
  const payload = {
    code: "NET-021",
    class: "bug",
    message: "Bug [NET-021]: corrupted SSE frame",
    detail: "corrupted SSE frame",
    causes: ["at crates\\net\\src\\sse.rs:142"],
    runId: "run-77",
    sourceFile: "crates\\net\\src\\sse.rs",
    sourceLine: 142,
    modulePath: "net::sse",
  };
  const parsed = parseAppError(payload);
  assert.equal(parsed.code, "NET-021");
  assert.equal(parsed.class, "bug");
  assert.equal(parsed.sourceFile, "crates/net/src/sse.rs");
  assert.equal(parsed.sourceLine, 142);
  assert.equal(parsed.modulePath, "net::sse");
  assert.equal(parsed.sourceLocation, "crates/net/src/sse.rs:142");

  // 2. Error wrapper with `.payload` (HTTP shell structured error)
  const wrapped = Object.assign(new Error(payload.message), { payload });
  const view = describeAppError(wrapped, t);
  assert.equal(view.code, "NET-021");
  assert.equal(view.sourceLocation, "crates/net/src/sse.rs:142");
  assert.equal(view.modulePath, "net::sse");
  // User-facing summary must never dump raw stack/file paths
  assert.ok(!view.summary.includes("crates/net/src/sse.rs"));
  // Copyable diagnostics & JSON preserve exact file:line & module
  assert.ok(view.diagnosticText.includes("location: crates/net/src/sse.rs:142"));
  assert.ok(view.diagnosticText.includes("module: net::sse"));
  const diagObj = JSON.parse(view.diagnosticJson);
  assert.equal(diagObj.sourceFile, "crates/net/src/sse.rs");
  assert.equal(diagObj.sourceLine, 142);
  assert.equal(diagObj.modulePath, "net::sse");

  // 3. Feedback prefill captures exact location for one-click reporting
  const prefill = buildFeedbackPrefill(wrapped, null, "conv-9");
  assert.equal(prefill.errorCode, "NET-021");
  assert.equal(prefill.sourceFile, "crates/net/src/sse.rs");
  assert.equal(prefill.sourceLine, 142);
  assert.equal(prefill.modulePath, "net::sse");
  assert.equal(prefill.runId, "run-77");
  assert.equal(prefill.conversationId, "conv-9");
  assert.ok(prefill.title.includes("NET-021"));
  assert.ok(prefill.title.includes("crates/net/src/sse.rs:142"));

  // 4. Plain-text fallback extracts [file:line] cleanly
  const plain = parseAppError(
    "[RUN-500] stream failed [crates/core/src/run/streaming.rs:265]",
  );
  assert.equal(plain.code, "RUN-500");
  assert.equal(plain.sourceFile, "crates/core/src/run/streaming.rs");
  assert.equal(plain.sourceLine, 265);
  assert.equal(plain.sourceLocation, "crates/core/src/run/streaming.rs:265");
});

test("[GWA-ERR-01] each gateway refusal code shows its own explanation and next step, not the generic key or network copy", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "gateway-refusal-errors.mjs");
  const locales = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "gateway-refusal-en.mjs").then((m) => m.en),
    loadTsModule("src/core/i18n/zh-CN.ts", "gateway-refusal-zh-cn.mjs").then((m) => m.zhCN),
    loadTsModule("src/core/i18n/zh-TW.ts", "gateway-refusal-zh-tw.mjs").then((m) => m.zhTW),
  ]);
  // [code, class, the gateway's words as the backend reports them, Settings action expected]
  const cases = [
    ["NET-050", "user_fixable", "Gateway returned HTTP 401: [API_KEY_REQUIRED] API key is required", true],
    ["NET-051", "user_fixable", "Gateway returned HTTP 401: [INVALID_API_KEY] Invalid API key", true],
    ["NET-052", "user_fixable", "Gateway returned HTTP 401: [API_KEY_DISABLED] API key is disabled", true],
    ["NET-053", "user_fixable", "Gateway returned HTTP 403: [API_KEY_EXPIRED] API key 已过期", true],
    ["NET-054", "user_fixable", "Gateway returned HTTP 401: [USER_INACTIVE] User account is not active", false],
    ["NET-055", "user_fixable", "Gateway returned HTTP 403: [INSUFFICIENT_BALANCE] Insufficient account balance", true],
    ["NET-056", "user_fixable", "Gateway returned HTTP 403: [GROUP_NOT_ALLOWED] API Key 所属专属分组不再允许当前用户使用", true],
    ["NET-057", "user_fixable", "Gateway returned HTTP 403: [ACCESS_DENIED] Access denied. Your IP is 10.0.0.2", true],
    ["NET-058", "user_fixable", "Gateway returned HTTP 403: insufficient account balance", true],
    ["NET-059", "user_fixable", "Gateway returned HTTP 429: API key 额度已用完", true],
    ["NET-060", "transient", "Gateway returned HTTP 429 (retry-after: 7s): group RPM limit exceeded", false],
    ["NET-061", "user_fixable", "Gateway returned HTTP 404: Model \"x\" is not supported by any configured account in this group", false],
    ["NET-062", "user_fixable", "Gateway returned HTTP 429: API key 7d rate limit exceeded", true],
  ];
  const seen = new Set();
  for (const dict of locales) {
    const t = (key) => dict[key] ?? key;
    for (const [code, cls, detail, settings] of cases) {
      const view = describeAppError({ code, class: cls, message: `[${code}] ${detail}`, detail, causes: [] }, t);
      assert.ok(view.summary && !view.summary.startsWith("error."), `${code} summary is translated`);
      assert.ok(view.nextStep && !view.nextStep.startsWith("error."), `${code} next step is translated`);
      assert.notEqual(view.summary, dict["error.gatewayAuth.summary"], code);
      assert.notEqual(view.summary, dict["error.net.summary"], code);
      assert.equal(view.action === "open_settings", settings, `${code} Settings action`);
      assert.equal(view.detail, detail, `${code} keeps the gateway's words`);
      seen.add(`${view.summary}\n${view.nextStep}`);
    }
  }
  assert.equal(seen.size, cases.length * locales.length, "every code has its own text in every language");
});

test("[GWA-ERR-01] the model refusal reads right for both gateway emitters and names none of the gateway's own accounts", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "gateway-model-errors.mjs");
  const locales = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "gateway-model-en.mjs").then((m) => m.en),
    loadTsModule("src/core/i18n/zh-CN.ts", "gateway-model-zh-cn.mjs").then((m) => m.zhCN),
    loadTsModule("src/core/i18n/zh-TW.ts", "gateway-model-zh-tw.mjs").then((m) => m.zhTW),
  ]);
  // sub2api handler/no_account_error.go:132 and server/middleware/group_model_allowlist.go:86.
  const details = [
    "Gateway returned HTTP 404: Model \"x\" is not supported by any configured account in this group",
    "Gateway returned HTTP 404: Model \"x\" is not available for this group",
  ];
  for (const dict of locales) {
    const t = (key) => dict[key] ?? key;
    for (const detail of details) {
      const view = describeAppError({ code: "NET-061", class: "user_fixable", message: `[NET-061] ${detail}`, detail, causes: [] }, t);
      // The gateway's upstream accounts are internal; the user's only account is their NOEXP account.
      assert.doesNotMatch(view.summary, /account|账号|帳號/i, view.summary);
      assert.doesNotMatch(view.nextStep, /account|账号|帳號/i, view.nextStep);
      assert.equal(view.detail, detail);
    }
  }
});
