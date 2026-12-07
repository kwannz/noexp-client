// 职责：守护三段式错误预填、真实反馈状态库的一键上报与独立抽屉的端到端提交边界。
// 边界与依赖：单元路径直接执行打包后的生产代码；状态库复用真实 loopback Rust 服务与 SQLite；浏览器路径复用 app-eval 场景夹具。
// 核心不变量：预填不丢摘要/详情/下一步；一键上报不覆盖草稿、并发的同一请求只提交一次；诊断失败与远端失败都不丢本地报告。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ShellClient } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { withApp, navigate } from "../bench/app-eval/fixture.mjs";
import { chromiumExecutable, clickElement, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const cacheDir = path.resolve(".test-cache");

test("[FB-QUICK-01] buildFeedbackPrefill preserves a ThreePartErrorView without inventing a detail", async (t) => {
  await mkdir(cacheDir, { recursive: true });
  const outDir = await mkdtemp(path.join(cacheDir, "feedback-quick-prefill-"));
  deferCleanup(t, () => rm(outDir, { recursive: true, force: true }));
  const { buildFeedbackPrefill } = await bundleAndImport(outDir, "src/core/errors/index.ts", "feedback-prefill.mjs");

  const view = {
    summary: "Gateway refused the request",
    detail: null,
    nextStep: "Check the API key and retry",
    code: "NET-001",
    class: "transient",
    runId: "run-feedback-1",
    sourceFile: "crates/net/src/http.rs",
    sourceLine: 214,
    modulePath: "net::http",
    sourceLocation: "crates/net/src/http.rs:214",
    diagnosticText: "code: NET-001",
    diagnosticJson: '{"schema":"noexp.feedback.diagnostics.v1"}',
  };
  const prefill = buildFeedbackPrefill(view, null, "conv-feedback-1");
  assert.equal(prefill.errorCode, "NET-001");
  assert.equal(prefill.runId, "run-feedback-1");
  assert.equal(prefill.conversationId, "conv-feedback-1");
  assert.equal(prefill.title, "[NET-001] (crates/net/src/http.rs:214)");
  assert.equal(prefill.diagnosticJson, view.diagnosticJson);
  assert.equal(prefill.description, "Gateway refused the request\nCheck the API key and retry");
  assert.doesNotMatch(prefill.description, /Unexpected error/);

  const withDetail = buildFeedbackPrefill({ ...view, detail: "Upstream returned 401", summary: "Gateway refused the request" });
  assert.equal(withDetail.description, "Gateway refused the request\nUpstream returned 401\nCheck the API key and retry");
  const deduped = buildFeedbackPrefill({ ...view, detail: "Gateway refused the request" });
  assert.equal(deduped.description, "Gateway refused the request\nCheck the API key and retry");
});

test("[FB-QUICK-02] the real feedback store syncs account email, preserves drafts, dedupes, and retains failed reports", { timeout: 180_000 }, async (t) => {
  await mkdir(cacheDir, { recursive: true });
  const bundleDir = await mkdtemp(path.join(cacheDir, "feedback-quick-store-"));
  deferCleanup(t, () => rm(bundleDir, { recursive: true, force: true }));
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-feedback-quick-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const distDir = path.join(scratch, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Feedback quick report</title>");

  const server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "data"), distDir });
  deferCleanup(t, () => server.stop());
  const peer = new ShellClient(server.port);
  await peer.openSession();
  deferCleanup(t, () => peer.close());

  const ui = await bundleHarness(bundleDir, "feedback-quick-store", [
    'export { useFeedbackStore, createEmptyFeedbackDraft } from "@/features/feedback/store";',
    'export { FeedbackDrawer } from "@/features/feedback/FeedbackDrawer";',
    'export { I18nProvider } from "@/core/i18n";',
    'export { ipc, createIpc } from "@/core/transport";',
    'export { createHttpShellClient } from "@/core/transport/httpShell";',
  ], { liveZustand: true });
  const httpClient = ui.createHttpShellClient({
    baseUrl: peer.origin,
    useGlobalBus: false,
    fetchImpl: (input, init = {}) => {
      const headers = new Headers(init.headers);
      headers.set("origin", peer.origin);
      if (peer.cookie) headers.set("cookie", peer.cookie);
      if (peer.csrf) headers.set("x-noexp-csrf", peer.csrf);
      return fetch(input, { ...init, headers });
    },
  });
  const realIpc = ui.createIpc((command) => httpClient.sendCommand(command));
  const ipc = ui.ipc;
  for (const method of ["listFeedback", "runDiagnose", "submitFeedback", "retryFeedbackUpload"]) {
    ipc[method] = (...args) => realIpc[method](...args);
  }

  const store = ui.useFeedbackStore;
  const state = () => store.getState();
  await state().prepareBlank();

  state().syncAccountEmail("first@example.com");
  assert.equal(state().draft.contactEmail, "first@example.com");
  state().syncAccountEmail("second@example.com");
  assert.equal(state().draft.contactEmail, "second@example.com");
  state().updateDraft({ contactEmail: "custom@example.com" });
  state().syncAccountEmail("third@example.com");
  assert.equal(state().draft.contactEmail, "custom@example.com", "account sync never overwrites a manual email");
  await state().prepareBlank();
  assert.equal(state().draft.contactEmail, "third@example.com", "prepareBlank restores the synced account email");
  assert.equal(state().contactEmailEditedByUser, false);

  state().updateDraft({ title: "Open compose title", description: "Open compose body", tags: ["keep-me"] });
  const draftBefore = JSON.parse(JSON.stringify(state().draft));
  const drawerHtml = renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.FeedbackDrawer, { open: true, onClose: () => {}, accountSignedIn: true, accountEmail: "third@example.com" })));
  assert.match(drawerHtml, /data-testid="feedback-quick-report-btn"/);
  assert.match(drawerHtml, /data-testid="feedback-account-badge"/);

  const diagnoseReport = await realIpc.runDiagnose();
  assert.ok(Array.isArray(diagnoseReport.items) && diagnoseReport.items.length > 0, "the real server returns a diagnose report");
  let diagnoseCalls = 0;
  ipc.runDiagnose = async () => {
    diagnoseCalls += 1;
    return diagnoseReport;
  };
  const realSubmit = ipc.submitFeedback;
  let submitCalls = 0;
  let submitted = null;
  ipc.submitFeedback = (payload) => {
    submitCalls += 1;
    submitted = payload;
    return realSubmit(payload);
  };

  state().setActiveTab("inbox");
  assert.equal(state().activeTab, "inbox");
  const quickReport = await state().quickReportAndUpload({
    title: "Quick merged report",
    description: "Merged detail",
    summary: "Merged summary",
    nextStep: "Retry the request",
    diagnosticText: "Trace: NET-001",
    errorCode: "NET-001",
    sourceFile: "crates/net/src/http.rs",
    sourceLine: 42,
    modulePath: "net::http",
    tags: ["custom"],
    contactEmail: null,
  });
  assert.ok(quickReport, "quick report succeeds against the real server");
  assert.equal(state().activeTab, "compose", "quick report brings its progress and receipt back to compose");
  assert.equal(diagnoseCalls, 1);
  assert.equal(submitCalls, 1);
  assert.equal(submitted.uploadToGateway, true);
  assert.ok(submitted.tags.includes("one-click"));
  assert.ok(submitted.tags.includes("custom"));
  assert.equal(submitted.contactEmail, "third@example.com");
  assert.match(submitted.description, /Merged detail/);
  assert.match(submitted.description, /Merged summary/);
  assert.match(submitted.description, /Retry the request/);
  assert.match(submitted.description, /Trace: NET-001/);
  assert.match(submitted.description, /Self-check: /);
  assert.equal(state().lastSubmittedReport?.id, quickReport.id);
  assert.ok(state().reports.some((report) => report.id === quickReport.id));
  assert.deepEqual(state().draft, draftBefore, "quick report never mutates the open compose draft");
  const diagnostics = JSON.parse(quickReport.diagnosticsJson);
  assert.equal(diagnostics.schema, "noexp.feedback.diagnostics.v1");
  assert.equal(diagnostics.remoteDelivery.contactEmail, "third@example.com");
  assert.ok(Array.isArray(diagnostics.recentLogs));
  assert.ok(diagnostics.recentLogs.length <= 20);
  assert.ok(!("messages" in diagnostics));

  ipc.submitFeedback = realSubmit;
  let dedupeSubmits = 0;
  let dedupeDiagnose = 0;
  ipc.runDiagnose = async () => {
    dedupeDiagnose += 1;
    return diagnoseReport;
  };
  ipc.submitFeedback = async (payload) => {
    dedupeSubmits += 1;
    await new Promise((resolve) => setTimeout(resolve, 120));
    return realSubmit(payload);
  };
  const dedupeInput = {
    title: "Dedupe quick report",
    description: "Dedupe body",
    summary: "Dedupe summary",
    errorCode: "NET-002",
    contactEmail: null,
  };
  const [first, second] = await Promise.all([
    state().quickReportAndUpload(dedupeInput),
    state().quickReportAndUpload(dedupeInput),
  ]);
  assert.ok(first && second);
  assert.equal(first.id, second.id, "the second caller joins the existing report promise");
  assert.equal(dedupeSubmits, 1, "identical concurrent quick reports submit once");
  assert.equal(dedupeDiagnose, 1);

  ipc.submitFeedback = async (payload) => {
    const saved = await realSubmit(payload);
    return { ...saved, remoteStatus: "failed", remoteTicketId: null };
  };
  const realRetry = ipc.retryFeedbackUpload;
  ipc.retryFeedbackUpload = async (feedbackId, contactEmail) => {
    const saved = await realRetry(feedbackId, contactEmail);
    return { ...saved, remoteStatus: "sent", remoteTicketId: "T-QUICK-1" };
  };
  const failedReport = await state().quickReportAndUpload({
    title: "Offline quick report",
    description: "Still saved locally",
    errorCode: "NET-003",
    contactEmail: null,
  });
  assert.ok(failedReport);
  assert.equal(failedReport.remoteStatus, "failed");
  assert.equal(state().lastSubmittedReport?.id, failedReport.id);
  assert.ok(state().reports.some((report) => report.id === failedReport.id));
  assert.equal(state().lastSubmittedReport?.remoteStatus, "failed");
  await state().retryUpload(failedReport.id);
  assert.equal(state().lastSubmittedReport?.remoteStatus, "sent");
  assert.equal(state().lastSubmittedReport?.remoteTicketId, "T-QUICK-1");
  assert.ok(state().reports.some((report) => report.id === failedReport.id && report.remoteTicketId === "T-QUICK-1"));
  assert.equal(state().retryingId, null);

  ipc.submitFeedback = realSubmit;
  ipc.runDiagnose = async () => {
    throw new Error("diagnose probe unavailable");
  };
  const gracefulReport = await state().quickReportAndUpload({
    title: "Diagnose failure report",
    description: "Still submitted after diagnose failure",
    errorCode: "NET-004",
    contactEmail: null,
  });
  assert.ok(gracefulReport, "diagnose failure never aborts the report");
  assert.equal(state().lastSubmittedReport?.id, gracefulReport.id);
  assert.match(gracefulReport.description, /Still submitted after diagnose failure/);
  assert.doesNotMatch(gracefulReport.description, /Self-check: /);
  assert.equal(state().submitting, false);
});

test("[FB-QUICK-03] the standalone feedback drawer writes a one-click report through the real app", { timeout: 180_000 }, async (t) => {
  if (!chromiumExecutable()) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  await withApp("feedback-quick-report", async (app) => {
    await navigate(app);
    await clickElement(app.page, 'aside [data-tool-entry="feedback"]');
    await until(() => app.page.evaluate(`(() => {
      const button = document.querySelector('[data-testid="feedback-quick-report-btn"]');
      return !!button && button.checkVisibility();
    })()`), "the standalone feedback drawer opens");
    await clickElement(app.page, '[data-testid="feedback-quick-report-btn"]');
    const saved = await until(async () => {
      try {
        const reports = await app.client.command("list_feedback", { limit: 20 });
        const report = reports.find((item) => item.tags.includes("one-click"));
        return report ?? null;
      } catch {
        return null;
      }
    }, "the real SQLite store receives the one-click report", 20_000);
    assert.ok(saved.tags.includes("one-click"));
    assert.equal(saved.remoteTicketId, null, "TEST_MODE suppresses the remote ticket");
    const diagnostics = JSON.parse(saved.diagnosticsJson);
    assert.equal(diagnostics.schema, "noexp.feedback.diagnostics.v1");
    assert.equal(diagnostics.remoteDelivery.status, "local_only");
    assert.ok(Array.isArray(diagnostics.recentLogs));
    assert.ok(diagnostics.recentLogs.length <= 20);
    assert.ok(!("messages" in diagnostics));
    const banner = await until(() => app.page.evaluate(`(() => {
      const retry = document.querySelector('[data-testid="feedback-banner-retry-btn"]');
      return retry && retry.checkVisibility() ? retry.closest('[role="status"]')?.textContent ?? "" : null;
    })()`), "the drawer shows the receipt banner with its retry action");
    assert.match(banner, /saved locally/i);
  });
});
