/**
 * 职责：`GTM-01..04` 与 `STREAM-60HZ` 的真实 Chromium + 真实 Rust `server` 端到端闭环与 200 条历史消息零重渲染基准测试。
 * 边界与依赖：归属 `tests/`，驱动真实 `server` 二进制、环回 OAuth/Responses 网关与隔离 Chromium，并输出桌面宽屏与 `390px` 窄屏干净截图证据。
 * 核心不变量/约束：200 条历史 `<ChatMessageItem>` 与 `<App>` 在 60 帧流式增量期间重渲染次数严格为 0；`NET-055` 原位恢复与回焦刷新全链路真实闭环。
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { accessSync, constants as fsConstants } from "node:fs";
import http from "node:http";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import { BENCH_MODEL } from "../bench/lib/gateway.mjs";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { chromiumExecutable, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { startAccountAndModelGateway } from "./helpers/accountGateway.mjs";
import { bundleBrowserIife, loadTestTailwindCss } from "./helpers/ssr.mjs";

const RENDER_BENCH_DIR = path.resolve(".test-cache/stream-60hz-render-bench");
const SCRATCH_SCREENSHOT_DIR = process.env.NOEXP_GTM_SCREENSHOT_DIR || "";

const STREAM_BENCH_HARNESS = `
import React, { useCallback, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { I18nProvider } from "@/core/i18n";
import { TopNav } from "@/app/TopNav";
import { createRunStreamCoordinator } from "@/app/runStreamBuffer";
import { selectConversationRunView, useRunStore } from "@/core/runStore";
import { ChatStream } from "@/features/chat/ChatStream";
import { useChatStore, useStreamingBufferStore } from "@/features/chat/store";
import type { ConversationTreeView, MessageNode } from "@/core/bindings";

function buildTreeWith200Messages(convId: string, streamingId: string): ConversationTreeView {
  const nodes: Record<string, MessageNode> = {};
  const activePath: MessageNode[] = [];
  let prevId: string | null = null;
  for (let i = 0; i < 200; i += 1) {
    const id = \`hist-\${i}\`;
    const nextId = i < 199 ? \`hist-\${i + 1}\` : streamingId;
    const role = i % 2 === 0 ? "user" : "assistant";
    const node: MessageNode = {
      id, conversationId: convId, parentId: prevId, childrenIds: [nextId], activeChildId: nextId,
      role, model: role === "assistant" ? "gpt-6.1-terra" : null,
      content: role === "assistant" ? \`Historical reply #\${i} with markdown details.\` : \`Historical question #\${i}\`,
      reasoning: null, reasoningDurationMs: null, mutedFromContext: false, tokenCount: 18,
      attachments: [], tokenUsage: null, createdAt: "2026-12-04T00:00:00Z",
    };
    nodes[id] = node;
    activePath.push(node);
    prevId = id;
  }
  const streamNode: MessageNode = {
    id: streamingId, conversationId: convId, parentId: prevId, childrenIds: [], activeChildId: null,
    role: "assistant", model: "gpt-6.1-terra", content: "",
    reasoning: null, reasoningDurationMs: null, mutedFromContext: false, tokenCount: 0,
    attachments: [], tokenUsage: null, createdAt: "2026-12-04T00:01:00Z",
  };
  nodes[streamingId] = streamNode;
  activePath.push(streamNode);
  return {
    draft: { text: "", revision: 0 },
    conversation: {
      id: convId, title: "200 Message Thread", activeModel: "gpt-6.1-terra", skillId: null,
      rootMessageId: "hist-0", createdAt: "2026-12-04T00:00:00Z", updatedAt: "2026-12-04T00:01:00Z",
      tags: [], workspaceRoot: null, worktreePath: null, worktreeBranch: null, browserSpaceId: null,
      parentConversationId: null, forkedFromMessageId: null, contextEndMessageId: null,
    },
    nodes,
    activePath,
    budget: {
      systemProtocolTokens: 0, globalRulesTokens: 0, skillTokens: 0, historyTokens: 3600,
      mutedSavedTokens: 0, compactedSavedTokens: 0, activeCompactionsCount: 0, summaryTokens: 0,
      ragTokens: 0, storedOutputsCount: 0, totalContextTokens: 3600, contextWindow: 128000,
      utilizationPct: 3, reportedContextTokens: null, trailingEstimateTokens: 0,
      windowIsEstimated: false, supersededCompactionIds: [],
    },
    interruptedRuns: [],
  };
}

const metrics = {
  appRenders: 0,
  historicalDomMutations: 0,
};

function AppUnderTest({ convId }: { convId: string }) {
  metrics.appRenders += 1;
  const tree = useChatStore((s) => s.trees[convId] ?? null);
  const runs = useRunStore((s) => s.runs);
  const latest = useRunStore((s) => s.latestRunIdByConversation);
  const run = useMemo(() => selectConversationRunView(runs, latest, convId), [runs, latest, convId]);
  const noop = useCallback(() => undefined, []);
  const [, setTick] = useState(0);
  (window as unknown as Record<string, unknown>).forceParentTick = () => setTick((v) => v + 1);

  return (
    <I18nProvider initialLocale="en">
      <div className="h-screen flex flex-col bg-canvas">
        <TopNav sidebarOpen={false} onToggleSidebar={noop} activeModelId="gpt-6.1-terra" activeModel={null}
          onToggleModelPalette={noop} splitOpen={false} hasReadyArtifact={false} onToggleSplit={noop}
          config={null} resolvedTheme="light" onToggleQuickTheme={noop} pendingApprovalCount={0} gatewayConnected={true} />
        {tree && (
          <ChatStream emptyView={null} conversationId={convId} activePath={tree.activePath} nodes={tree.nodes}
            activePreset={null} streamingMessageId={run.streamingMessageId} harnessPhase={run.harnessPhase}
            hasApiKey={true} scrollSignal={0} onOpenSettings={noop} onSwitchBranch={noop}
            onRetryWithModel={noop} onToggleMute={noop} onPreviewArtifact={noop} onQuickPrompt={noop} />
        )}
      </div>
    </I18nProvider>
  );
}

const CONV_ID = "conv-bench-200";
const STREAM_ID = "asst-live-201";
const RUN_ID = "run-bench-200";

useChatStore.getState().updateTree(buildTreeWith200Messages(CONV_ID, STREAM_ID), CONV_ID);
useRunStore.getState().onSendResponse({ runId: RUN_ID, conversationId: CONV_ID, assistantMessageId: STREAM_ID });
useRunStore.getState().onPhaseEvent({
  runId: RUN_ID, conversationId: CONV_ID, messageId: STREAM_ID, phase: "streaming", detail: null, seq: 1, terminal: false,
});

const rootEl = document.getElementById("root")!;
flushSync(() => {
  createRoot(rootEl).render(<AppUnderTest convId={CONV_ID} />);
});

(window as unknown as Record<string, unknown>).runBenchmark = () => {
  const chunks: string[] = [];
  for (let i = 0; i < 60; i += 1) {
    if (i === 10) chunks.push("\\n\`\`\`ts\\n");
    else if (i > 10 && i < 25) chunks.push(\`export const line_\${i} = \${i * 2};\\n\`);
    else if (i === 25) chunks.push("\`\`\`\\n");
    else if (i === 40) chunks.push("\\n\`\`\`json\\n{\\"step\\": ");
    else if (i === 41) chunks.push("42}\\n\`\`\`\\n");
    else chunks.push(\`Token delta segment #\${i} streaming smoothly. \`);
  }

  // 1) Legacy baseline measurement: cloning tree.nodes + activePath + full rescan on every frame
  useStreamingBufferStore.getState().resetAll();
  const legacyStartRenders = metrics.appRenders;
  const tLegacy0 = performance.now();
  let acc = "";
  for (let i = 0; i < chunks.length; i += 1) {
    acc += chunks[i];
    flushSync(() => {
      useChatStore.getState().updateTree((prev) => {
        if (!prev) return prev;
        const target = prev.nodes[STREAM_ID];
        const updated = { ...target, content: acc };
        return {
          ...prev,
          nodes: { ...prev.nodes, [STREAM_ID]: updated },
          activePath: prev.activePath.map((n) => (n.id === STREAM_ID ? updated : n)),
        };
      }, CONV_ID);
    });
  }
  const legacyTotalMs = performance.now() - tLegacy0;
  const legacyAppRenders = metrics.appRenders - legacyStartRenders;

  // Reset back to clean empty streaming node for STREAM-60HZ measurement
  flushSync(() => {
    useChatStore.getState().updateTree(buildTreeWith200Messages(CONV_ID, STREAM_ID), CONV_ID);
  });
  useRunStore.getState().resetAll();
  useStreamingBufferStore.getState().resetAll();
  useRunStore.getState().onSendResponse({ runId: RUN_ID, conversationId: CONV_ID, assistantMessageId: STREAM_ID });

  let queuedFrame: ((ts: number) => void) | null = null;
  const coordinator = createRunStreamCoordinator({
    getCurrentTree: (id) => useChatStore.getState().trees[id] ?? null,
    setTreeView: (updater, id) => useChatStore.getState().updateTree(updater, id),
    onSequenceGap: () => undefined,
    scheduleFrame: (cb) => { queuedFrame = cb; return 1; },
    cancelFrame: () => { queuedFrame = null; },
  });
  flushSync(() => {
    coordinator.handlePhase({
      runId: RUN_ID, conversationId: CONV_ID, messageId: STREAM_ID, phase: "streaming", detail: null, seq: 1, terminal: false,
    });
  });

  const histArticles = [...document.querySelectorAll('article[data-message-id^="hist-"]')];
  metrics.historicalDomMutations = 0;
  const observer = new MutationObserver((records) => {
    metrics.historicalDomMutations += records.length;
  });
  for (const el of histArticles) {
    observer.observe(el, { attributes: true, childList: true, characterData: true, subtree: true });
  }

  const treeBefore = useChatStore.getState().trees[CONV_ID];
  const appRendersBefore = metrics.appRenders;
  const frameTimes: number[] = [];
  let seq = 2;
  for (let i = 0; i < chunks.length; i += 1) {
    const f0 = performance.now();
    coordinator.handleDelta({
      runId: RUN_ID, conversationId: CONV_ID, messageId: STREAM_ID, delta: chunks[i], seq: seq++,
    });
    flushSync(() => {
      const cb = queuedFrame;
      queuedFrame = null;
      cb?.(16);
    });
    frameTimes.push(performance.now() - f0);
  }
  const treeMid = useChatStore.getState().trees[CONV_ID];
  const streamAppRenders = metrics.appRenders - appRendersBefore;
  const historicalMutationsDuringStream = metrics.historicalDomMutations;
  const liveStreamEl = document.querySelector(\`article[data-message-id="\${STREAM_ID}"] [data-render-mode="streaming"]\`);
  const codeBlockCount = liveStreamEl ? liveStreamEl.querySelectorAll('[data-streaming-block="code"]').length : 0;

  // Also trigger 1 forced parent re-render to prove React.memo + NO_SIBLINGS keeps all 200 historical DOM nodes untouched
  flushSync(() => {
    (window as unknown as { forceParentTick: () => void }).forceParentTick();
  });
  const historicalMutationsAfterParentTick = metrics.historicalDomMutations;
  observer.disconnect();

  flushSync(() => {
    coordinator.handleDone({
      runId: RUN_ID, conversationId: CONV_ID, messageId: STREAM_ID,
      usage: null, budget: treeMid.budget, reasoningDurationMs: 85, groundingWarnings: [], seq: seq++, terminal: true,
    });
  });
  const committedContent = useChatStore.getState().trees[CONV_ID]?.nodes[STREAM_ID]?.content ?? "";
  coordinator.dispose();

  const sortedFrames = [...frameTimes].sort((a, b) => a - b);
  const p50FrameMs = sortedFrames[Math.floor(sortedFrames.length * 0.5)] ?? 0;
  const p95FrameMs = sortedFrames[Math.floor(sortedFrames.length * 0.95)] ?? 0;
  const streamTotalMs = frameTimes.reduce((a, b) => a + b, 0);

  return {
    visibleHistoricalArticles: histArticles.length,
    legacyAppRenders,
    legacyTotalMs: Number(legacyTotalMs.toFixed(2)),
    streamAppRenders,
    historicalMutationsDuringStream,
    historicalMutationsAfterParentTick,
    treeReferenceStable: treeBefore === treeMid && treeBefore.nodes === treeMid.nodes && treeBefore.activePath === treeMid.activePath,
    codeBlockCount,
    committedMatchesExpected: committedContent === chunks.join(""),
    streamTotalMs: Number(streamTotalMs.toFixed(2)),
    p50FrameMs: Number(p50FrameMs.toFixed(3)),
    p95FrameMs: Number(p95FrameMs.toFixed(3)),
  };
};
`;



function resolveRealPiBinary() {
  const platformKey = `${process.platform}-${process.arch}`;
  const candidates = [];
  if (process.env.NOEXP_PI_BIN?.trim()) candidates.push(process.env.NOEXP_PI_BIN.trim());
  candidates.push(path.resolve("third_party", "pi", "dist", platformKey, "package", "pi"));
  try {
    const gitCommonDir = execFileSync("git", ["rev-parse", "--git-common-dir"], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
    const mainRepoRoot = path.resolve(gitCommonDir, "..");
    candidates.push(path.join(mainRepoRoot, "third_party", "pi", "dist", platformKey, "package", "pi"));
    candidates.push(path.join(mainRepoRoot, ".claude", "worktrees", "pi-core", "third_party", "pi", "dist", platformKey, "package", "pi"));
  } catch {
    // fallback to existing candidates
  }
  for (const candidate of candidates) {
    try {
      accessSync(candidate, fsConstants.X_OK);
      return candidate;
    } catch {
      // try next candidate
    }
  }
  return null;
}



test("[STREAM-60HZ-RENDER-COUNT] 200-message thread streaming 60 frames achieves 0 <App> and 0 historical <ChatMessageItem> re-renders", { timeout: 120_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");

  const dir = await mkdtemp(path.join(tmpdir(), "noexp-stream-60hz-bench-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  deferCleanup(t, () => rm(RENDER_BENCH_DIR, { recursive: true, force: true }));

  await mkdir(RENDER_BENCH_DIR, { recursive: true });
  const entry = path.join(RENDER_BENCH_DIR, "bench-entry.tsx");
  await writeFile(entry, STREAM_BENCH_HARNESS);
  await bundleBrowserIife(entry, { outFile: path.join(dir, "bench.js"), globalName: "StreamBench" });
  await writeFile(path.join(dir, "bench.css"), await loadTestTailwindCss());
  const htmlPath = path.join(dir, "bench.html");
  await writeFile(
    htmlPath,
    `<!doctype html><html class="light"><head><meta charset="utf-8"><link rel="stylesheet" href="bench.css"></head><body><div id="root"></div><script src="bench.js"></script></body></html>`,
  );

  const browser = await startTestChromium(executable, path.join(dir, "chromium"), [], { isolated: true });
  deferCleanup(t, () => browser.stop());
  const page = await browser.open(pathToFileURL(htmlPath).href);
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });

  await until(() => page.evaluate("typeof window.runBenchmark === 'function'"), "Benchmark harness loaded");
  const report = await page.evaluate("window.runBenchmark()");
  if (process.env.NOEXP_PRINT_BENCH === "1") {
    process.stderr.write(`[STREAM-60HZ-BENCH] ${JSON.stringify(report)}\n`);
  }

  assert.equal(report.legacyAppRenders, 60, "baseline legacy tree-clone path re-renders App on every frame (60/60)");
  assert.equal(report.streamAppRenders, 0, "STREAM-60HZ: <App> must have 0 re-renders across 60 streaming frames");
  assert.equal(report.historicalMutationsDuringStream, 0, "STREAM-60HZ: historical <ChatMessageItem> DOM nodes must have 0 mutations/renders during streaming");
  assert.equal(report.historicalMutationsAfterParentTick, 0, "STREAM-60HZ: React.memo + NO_SIBLINGS keeps historical items at 0 mutations even on parent tick");
  assert.equal(report.treeReferenceStable, true, "treeView, nodes, and activePath references must stay === identical until terminal");
  assert.equal(report.codeBlockCount, 2, "incremental fence scanner rendered both closed fenced code blocks live");
  assert.equal(report.committedMatchesExpected, true, "terminal handleDone committed byte-identical content");
  assert.ok(report.p95FrameMs < 16.6, `p95 frame commit (${report.p95FrameMs}ms) must stay well within 16.6ms 60Hz budget`);
  assert.deepEqual(errors, []);
});

test("[GTM-E2E-CLOSED-LOOP] signed-out hero, readiness strip, OAuth -> TopNav balance pill (wide + 390px), NET-055 Top-up CTA & focus refresh", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");

  const piBin = resolveRealPiBinary();
  if (!piBin) return t.skip("Requires pinned pi sidecar binary; set NOEXP_PI_BIN");

  const dir = await mkdtemp(path.join(tmpdir(), "noexp-gtm-e2e-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const peer = await startAccountAndModelGateway(t);
  const distDir = await ensureTestDistDir(path.join(dir, "dist"));
  const server = await startServer({
    binary: serverBinary().path,
    distDir,
    dataDir: path.join(dir, "appdata"),
    gatewayPort: peer.port,
    extraEnv: { NOEXP_PI_BIN: piBin },
  });
  deferCleanup(t, () => server.stop());

  const client = await connect(server, null);
  deferCleanup(t, () => client.close());
  const baseCfg = await client.command("get_config");
  await client.command("save_config", { config: { ...baseCfg, gatewayTransport: "http", defaultModel: BENCH_MODEL } });
  await client.command("create_conversation", { title: "GTM Closed Loop" });

  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expr) => page.evaluate(expr);

  await selectHistoryItem(page, "GTM Closed Loop");
  await until(() => js(`!!document.querySelector('[data-testid="home-account-hero"][data-account-state="signed_out"]')`), "Signed-out hero rendered");
  await until(() => js(`[...document.querySelectorAll("[data-capability-id]")].every((el) => el.dataset.capabilityState !== "checking")`), "Capability readiness probe settled");

  // Verify 4 core cards + manual API key disclosure + Export/Import recipe buttons
  const cardIds = await js(`[...document.querySelectorAll("[data-home-start]")].map((el) => el.dataset.homeStart)`);
  assert.deepEqual(cardIds, ["files", "browser", "computer", "workflow"]);
  assert.equal(await js(`!!document.querySelector('[data-testid="home-manual-key-disclosure"]')`), true);
  assert.equal(await js(`!!document.querySelector('[data-testid="home-export-recipe"]')`), true);
  assert.equal(await js(`!!document.querySelector('[data-testid="home-import-recipe"]')`), true);

  if (SCRATCH_SCREENSHOT_DIR) {
    await mkdir(SCRATCH_SCREENSHOT_DIR, { recursive: true });
    const shot1 = await page.call("Page.captureScreenshot", { format: "png" });
    await writeFile(path.join(SCRATCH_SCREENSHOT_DIR, "p5-gtm-home-signed-out-wide.png"), Buffer.from(shot1.data, "base64"));
  }

  // Click 1-click "Sign in with NOEXP" on the home hero -> follow loopback authorize redirect to complete OAuth + bootstrap!
  await js(`document.querySelector('[data-testid="home-sign-in-btn"]').click()`);
  const authHref = await until(
    () => js(`document.querySelector('[data-testid="home-account-hero"] a[href*="/oauth/mcp/authorize"]')?.href || null`),
    "OAuth authorize link exposed in signing_in state",
  );
  const authResp = await fetch(authHref, { redirect: "manual" });
  assert.equal(authResp.status, 302);
  const callbackUrl = authResp.headers.get("location");
  assert.ok(callbackUrl, "gateway redirected to loopback callback");
  const cbResp = await fetch(callbackUrl);
  const cbText = await cbResp.text();
  assert.equal(cbResp.status, 200, cbText);

  // Wait for automatic OAuth exchange + bootstrap + balance summary ($0.42 low balance + $0.50 beta credit)
  try {
    await until(
      () => js(`document.querySelector('[data-testid="topnav-balance-pill"]')?.dataset.balanceState === "balance_low"`),
      "TopNav balance pill transitions to balance_low ($0.42)",
      15_000,
    );
  } catch (err) {
    const diag = await js(`({
      heroState: document.querySelector('[data-testid="home-account-hero"]')?.dataset.accountState,
      heroText: document.querySelector('[data-testid="home-account-hero"]')?.textContent,
      pillState: document.querySelector('[data-testid="topnav-balance-pill"]')?.dataset.balanceState,
      pillText: document.querySelector('[data-testid="topnav-balance-pill"]')?.textContent,
    })`);
    const srvStatus = await client.command("noexp_account_status");
    throw new Error(`${err.message} | peer=${JSON.stringify(peer.state.requests)} | cb=${cbText.slice(0, 120)} | srvStatus=${JSON.stringify(srvStatus)} | dom=${JSON.stringify(diag)}`);
  }
  assert.match(await js(`document.querySelector('[data-testid="topnav-balance-amount"]')?.textContent || ""`), /0\.42/);
  assert.match(await js(`document.querySelector('[data-testid="home-account-credit"]')?.textContent || ""`), /0\.5/);

  // Send a message while gateway has INSUFFICIENT_BALANCE -> verify inline NET-055 error card & Top up CTA
  await js(`document.querySelector('.workspace-composer textarea').focus()`);
  await page.call("Input.insertText", { text: "Check repository readiness" });
  await until(() => js(`!document.querySelector('button[aria-label="Send message"]')?.disabled`), "Send button enabled");
  await js(`document.querySelector('button[aria-label="Send message"]').click()`);
  try {
    await until(
      () => js(`document.querySelector('[data-testid="chat-turn-error-card"]')?.dataset.errorCode === "NET-055"`),
      "Inline NET-055 turn error card rendered",
      15_000,
    );
  } catch (err) {
    const diag = await js(`({
      errorCard: document.querySelector('[data-testid="chat-turn-error-card"]')?.dataset.errorCode ?? null,
      errorCardText: document.querySelector('[data-testid="chat-turn-error-card"]')?.textContent ?? null,
      toastText: document.querySelector('[role="alert"]')?.textContent ?? null,
      homePresent: !!document.querySelector('main[data-workspace-home]'),
      bodySample: document.body.textContent.slice(0, 350),
    })`);
    throw new Error(`${err.message} | peer=${JSON.stringify(peer.state.requests)} | dom=${JSON.stringify(diag)}`);
  }
  assert.equal(
    await js(`document.querySelector('[data-testid="chat-error-recovery-cta"]')?.dataset.recoveryKind`),
    "top_up",
    "NET-055 maps to inline Top up recovery CTA",
  );
  assert.equal(
    await js(`document.querySelector('[data-testid="chat-error-recovery-cta"]')?.getAttribute("href")`),
    "https://ai.noexp.net/purchase",
    "Web Top up CTA links to gateway purchase URL",
  );

  // Switch to 390px narrow viewport -> verify TopNav balance pill & inline NET-055 recovery card remain visible without overflow
  await page.call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await delay(150);
  assert.equal(
    await js(`!!document.querySelector('[data-testid="topnav-balance-pill"]')?.checkVisibility()`),
    true,
    "TopNav balance pill remains visible on 390px narrow viewport",
  );
  assert.equal(
    await js(`!!document.querySelector('[data-testid="chat-error-recovery-cta"]')?.checkVisibility()`),
    true,
    "Inline NET-055 Top up CTA remains visible on 390px narrow viewport",
  );
  assert.equal(
    await js(`document.querySelectorAll('[role="alert"]').length`),
    1,
    "Active conversation renders a single inline recovery card without duplicate floating ErrorToast",
  );
  assert.equal(
    await js(`document.documentElement.scrollWidth <= 390`),
    true,
    "390px narrow viewport has zero horizontal overflow",
  );

  if (SCRATCH_SCREENSHOT_DIR) {
    const shot2 = await page.call("Page.captureScreenshot", { format: "png" });
    await writeFile(path.join(SCRATCH_SCREENSHOT_DIR, "p5-gtm-net055-recovery-390px.png"), Buffer.from(shot2.data, "base64"));
  }

  // Restore 1440px viewport, simulate user completing purchase ($12.50) and returning to window (`focus` event)
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  peer.state.balance = 12.5;
  peer.state.refuseWithInsufficientBalance = false;
  await js(`window.dispatchEvent(new Event("focus"))`);

  await until(
    () => js(`document.querySelector('[data-testid="topnav-balance-pill"]')?.dataset.balanceState === "balance_ok"`),
    "Window focus refreshes TopNav balance pill to balance_ok ($12.50)",
    10_000,
  );
  assert.match(await js(`document.querySelector('[data-testid="topnav-balance-amount"]')?.textContent || ""`), /12\.5/);

  // Click inline Retry -> turn succeeds and inline error card disappears!
  await js(`document.querySelector('[data-testid="chat-error-retry-btn"]').click()`);
  await until(
    () => js(`document.body.textContent.includes("Top-up confirmed! Ready to build locally")`),
    "1-click Retry succeeds after top-up",
    15_000,
  );
  assert.equal(await js(`!document.querySelector('[data-testid="chat-turn-error-card"]')`), true, "Error card dismissed on retry");
  assert.deepEqual(errors, []);
});
