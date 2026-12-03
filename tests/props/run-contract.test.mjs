/**
 * 职责：前端与 HTTP/SSE 壳层的内核无关黑盒契约测试（`fast-check` + 真实 `server` 进程 + 环回 Responses 网关）。
 * 边界与依赖：位于 `tests/props/`，零引用任何 `core/run` 内部实现，仅驱动 `httpShell` 公共命令、SSE 事件流与 `useRunStore`。
 * 核心不变量/约束：覆盖事件生命周期与首帧重放、`NET-050..062` 拒答与 `AttemptReset`、带附件压缩无静默截断、密钥隔离及 `Plan` 模式零写入。
 */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import fc from "fast-check";
import { createGateway, BENCH_MODEL } from "../../bench/lib/gateway.mjs";
import { startServer } from "../../bench/lib/server.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "../helpers/ssr.mjs";

const GATEWAY_SECRET = "sk-ts-contract-gateway-secret-7711";
const PALACE_SECRET = "qdr-ts-contract-palace-secret-6622";
const CACHE_DIR = path.resolve(".test-cache", "run-contract");

test.after(async () => {
  await rm(CACHE_DIR, { recursive: true, force: true });
});

async function waitFor(predicate, description, timeoutMs = 12_000) {
  const deadline = Date.now() + timeoutMs;
  while (!predicate()) {
    assert.ok(Date.now() < deadline, `Timed out waiting for: ${description}`);
    await delay(15);
  }
}

async function createContractHarness() {
  const [{ createHttpShellClient }, { useRunStore }] = await Promise.all([
    bundleAndImport(path.join(CACHE_DIR, "http"), "src/core/transport/httpShell.ts", "httpShell.mjs"),
    bundleAndImport(path.join(CACHE_DIR, "store"), "src/core/runStore.ts", "runStore.mjs"),
  ]);

  const dir = await mkdtemp(path.join(tmpdir(), "noexp-run-contract-"));
  const distDir = path.join(dir, "dist");
  const dataDir = path.join(dir, "data");
  const workspaceDir = path.join(dir, "workspace");
  let gateway = null;
  let server = null;
  try {
    await mkdir(distDir, { recursive: true });
    await mkdir(workspaceDir, { recursive: true });
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Contract Shell</title>");
    await writeFile(path.join(workspaceDir, "notes.txt"), "seed-workspace-line\n");
    await writeFile(path.join(workspaceDir, ".env"), "LOCAL_ENV_SECRET=1\n");

    gateway = await createGateway({ models: [BENCH_MODEL] });
    gateway.state.captureText = true;

    const binary = serverBinary().path;
    server = await startServer({
      binary,
      distDir,
      dataDir,
      extraEnv: {
        NOEXP_TEST_MODE: "1",
        NOEXP_SECRET_BACKEND: "file",
        NOEXP_TEST_GATEWAY_ADDR: `127.0.0.1:${gateway.port}`,
      },
    });
  } catch (err) {
    if (server?.isRunning()) await server.stop().catch(() => {});
    if (gateway) await gateway.close().catch(() => {});
    await rm(dir, { recursive: true, force: true }).catch(() => {});
    throw err;
  }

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
  const baseCfg = await client.sendCommand({ cmd: "get_config" });
  await client.sendCommand({
    cmd: "save_config",
    args: {
      config: {
        ...baseCfg,
        gatewayTransport: "http",
        apiKey: GATEWAY_SECRET,
      },
    },
  });
  await client.sendCommand({ cmd: "sync_gateway_models" });

  const recordedEvents = [];
  const unsubs = await Promise.all(
    [
      "run:phase",
      "run:delta",
      "run:reasoning",
      "run:usage",
      "run:attempt_reset",
      "run:done",
      "run:error",
      "compaction:start",
      "compaction:end",
    ].map((eventName) =>
      client.listen(eventName, (payload) => {
        recordedEvents.push({ event: eventName, payload });
      }),
    ),
  );

  return {
    dir,
    dataDir,
    workspaceDir,
    gateway,
    server,
    client,
    useRunStore,
    recordedEvents,
    eventsForRun(runId) {
      return recordedEvents.filter((e) => e.payload?.runId === runId);
    },
    async close() {
      for (const unsub of unsubs.reverse()) {
        try {
          unsub();
        } catch {
          // listener already closed
        }
      }
      if (server.isRunning()) await server.stop();
      await gateway.close();
      await rm(dir, { recursive: true, force: true });
    },
  };
}

test("[Contract] black-box HTTP/SSE lifecycle, head-gap replay, NET-050..062, compaction, and Plan/secret isolation", async () => {
  const h = await createContractHarness();
  try {
    // Wait briefly so the live SSE listener connection is open before first run
    await delay(60);

    // =========================================================================
    // (a) Event lifecycle + head-gap replay (sinceSeq: 0) with fast-check chunks
    // =========================================================================
    const chunkBatches = fc.sample(
      fc.array(fc.stringMatching(/^[a-zA-Z0-9_-]{1,10}$/), { minLength: 1, maxLength: 4 }),
      6,
    );
    let idx = 0;
    for (const chunks of chunkBatches) {
      idx += 1;
      const tag = `life_${idx}`;
      h.gateway.on(tag, { chunks });
      const conv = await h.client.sendCommand({
        cmd: "create_conversation",
        args: { title: `Life ${idx}`, activeModel: BENCH_MODEL, skillId: null },
      });
      const started = await h.client.sendCommand({
        cmd: "send_message",
        args: {
          req: {
            conversationId: conv.id,
            parentId: null,
            content: `[[${tag}]] hello`,
            model: BENCH_MODEL,
            skillId: null,
            attachments: [],
            enableThinking: false,
            enableBrowser: false,
          },
        },
      });
      await waitFor(
        () => h.eventsForRun(started.runId).some((e) => e.event === "run:done"),
        `run:done for ${tag}`,
      );
      await delay(20);
      const runEvs = h.eventsForRun(started.runId);
      const termPhases = runEvs.filter(
        (e) =>
          e.event === "run:phase" &&
          ["completed", "cancelled", "failed", "interrupted"].includes(e.payload.phase),
      );
      assert.equal(termPhases.length, 1, "strictly 1 terminal RunPhase");
      assert.equal(termPhases[0].payload.phase, "completed");

      // Verify head-gap detection + live replay from sinceSeq: 0 through real server /api/events/replay
      h.useRunStore.getState().resetAll();
      h.useRunStore.getState().onSendResponse({
        runId: started.runId,
        conversationId: conv.id,
        assistantMessageId: started.assistantMessageId,
      });
      // Feed the second event first (simulating dropped seq=1 head frame)
      assert.ok(runEvs.length >= 2);
      const second = runEvs[1];
      const gapRes =
        second.event === "run:delta"
          ? h.useRunStore.getState().onStreamEvent(second.payload)
          : second.event === "run:phase"
            ? h.useRunStore.getState().onPhaseEvent(second.payload)
            : h.useRunStore.getState().onDoneEvent(second.payload);
      assert.equal(gapRes.applied, false);
      assert.deepEqual(gapRes.gap, {
        runId: started.runId,
        expectedSeq: 1,
        receivedSeq: 2,
      });

      const replayBatch = await h.client.replayEvents({
        runId: started.runId,
        sinceSeq: gapRes.gap.expectedSeq - 1,
      });
      assert.equal(replayBatch.resyncRequired, false);
      assert.equal(replayBatch.events.length, runEvs.length);
      for (const item of replayBatch.events) {
        const st = h.useRunStore.getState();
        const res =
          item.event === "run:phase"
            ? st.onPhaseEvent(item.payload)
            : item.event === "run:delta" || item.event === "run:reasoning" || item.event === "run:usage"
              ? st.onStreamEvent(item.payload)
              : item.event === "run:attempt_reset"
                ? st.onAttemptResetEvent(item.payload)
                : item.event === "run:done"
                  ? st.onDoneEvent(item.payload)
                  : st.onErrorEvent(item.payload);
        assert.equal(res.gap, null);
      }
      assert.equal(h.useRunStore.getState().runs[started.runId].phase, "completed");
      assert.equal(h.useRunStore.getState().runs[started.runId].terminal, true);
    }

    // Mid-stream cancel contract over HTTP/SSE
    let releasePause;
    const pausePromise = new Promise((r) => {
      releasePause = r;
    });
    h.gateway.on("cancel_mid", {
      chunks: ["first-chunk-", "never-sent"],
      pauseBeforeChunk: { index: 1, resume: pausePromise },
    });
    const cancelConv = await h.client.sendCommand({
      cmd: "create_conversation",
      args: { title: "Cancel", activeModel: BENCH_MODEL, skillId: null },
    });
    const cancelStarted = await h.client.sendCommand({
      cmd: "send_message",
      args: {
        req: {
          conversationId: cancelConv.id,
          parentId: null,
          content: "[[cancel_mid]] stream and stop",
          model: BENCH_MODEL,
          skillId: null,
          attachments: [],
          enableThinking: false,
          enableBrowser: false,
        },
      },
    });
    await waitFor(
      () => h.eventsForRun(cancelStarted.runId).some((e) => e.event === "run:delta"),
      "first delta before cancel",
    );
    await h.client.sendCommand({ cmd: "cancel_run", args: { runId: cancelStarted.runId } });
    releasePause();
    await waitFor(
      () =>
        h
          .eventsForRun(cancelStarted.runId)
          .some((e) => e.event === "run:phase" && e.payload.phase === "cancelled"),
      "cancelled RunPhase",
    );
    const cancelTree = await h.client.sendCommand({
      cmd: "get_conversation_tree",
      args: { conversationId: cancelConv.id },
    });
    assert.equal(cancelTree.nodes[cancelStarted.assistantMessageId].content, "first-chunk-");

    // =========================================================================
    // (b) Gateway wire contract: NET-050..062, Retry-After <= 120s, AttemptReset
    // =========================================================================
    const refusalTable = [
      [401, {}, { code: "API_KEY_REQUIRED", message: "missing key" }, "NET-050"],
      [401, {}, { code: "INVALID_API_KEY", message: "bad key" }, "NET-051"],
      [403, {}, { code: "INSUFFICIENT_BALANCE", message: "empty balance" }, "NET-055"],
      [429, {}, { error: { type: "insufficient_quota", message: "quota spent" } }, "NET-059"],
      [404, {}, { error: { type: "model_not_found", message: "unknown model" } }, "NET-061"],
      [
        429,
        { "retry-after": "3600" },
        { error: { type: "rate_limit_exceeded", message: "daily window" } },
        "NET-062",
      ],
    ];
    for (const [status, headers, jsonBody, expectedCode] of refusalTable) {
      const tag = `ref_${expectedCode.toLowerCase().replace("-", "_")}`;
      h.gateway.on(tag, { status, headers, jsonBody });
      const conv = await h.client.sendCommand({
        cmd: "create_conversation",
        args: { title: expectedCode, activeModel: BENCH_MODEL, skillId: null },
      });
      const started = await h.client.sendCommand({
        cmd: "send_message",
        args: {
          req: {
            conversationId: conv.id,
            parentId: null,
            content: `[[${tag}]] test refusal`,
            model: BENCH_MODEL,
            skillId: null,
            attachments: [],
            enableThinking: false,
            enableBrowser: false,
          },
        },
      });
      await waitFor(
        () =>
          h
            .eventsForRun(started.runId)
            .some((e) => e.event === "run:phase" && e.payload.phase === "failed"),
        `failed phase for ${expectedCode}`,
      );
      const errEv = h
        .eventsForRun(started.runId)
        .find((e) => e.event === "run:error" && e.payload.terminal);
      assert.ok(errEv, `terminal run:error expected for ${expectedCode}`);
      assert.equal(errEv.payload.errorCode, expectedCode);
      assert.equal(h.gateway.byTag(tag).length, 1, `${expectedCode} must not retry`);
    }

    // NET-060 (Retry-After <= 120s) retries once and emits run:attempt_reset before retry deltas
    h.gateway.on("retry_060", (_rec, attempt) =>
      attempt === 0
        ? {
            status: 429,
            headers: { "retry-after": "0" },
            jsonBody: { error: { type: "rate_limit_exceeded", message: "rpm burst" } },
          }
        : { chunks: ["recovered-", "ok"] },
    );
    const retryConv = await h.client.sendCommand({
      cmd: "create_conversation",
      args: { title: "NET-060", activeModel: BENCH_MODEL, skillId: null },
    });
    const retryStarted = await h.client.sendCommand({
      cmd: "send_message",
      args: {
        req: {
          conversationId: retryConv.id,
          parentId: null,
          content: "[[retry_060]] transient rpm",
          model: BENCH_MODEL,
          skillId: null,
          attachments: [],
          enableThinking: false,
          enableBrowser: false,
        },
      },
    });
    await waitFor(
      () => h.eventsForRun(retryStarted.runId).some((e) => e.event === "run:done"),
      "NET-060 recovery run:done",
    );
    const retryEvs = h.eventsForRun(retryStarted.runId);
    const resetEv = retryEvs.find((e) => e.event === "run:attempt_reset");
    const deltaEv = retryEvs.find((e) => e.event === "run:delta");
    assert.ok(resetEv && deltaEv, "AttemptReset and retry Delta must both arrive");
    assert.ok(resetEv.payload.seq < deltaEv.payload.seq, "AttemptReset must precede retry Delta");

    // =========================================================================
    // (c) Context & attachment compaction without silent truncation
    // =========================================================================
    const cfgNow = await h.client.sendCommand({ cmd: "get_config" });
    await h.client.sendCommand({
      cmd: "save_config",
      args: {
        config: {
          ...cfgNow,
          apiKey: GATEWAY_SECRET,
          compaction: {
            ...cfgNow.compaction,
            keepRecentTokens: 1,
          },
        },
      },
    });

    const oversizedAttachment = `CONTRACT_ATT_MARKER_${"z".repeat(2_150)}`;
    const attBase64 = Buffer.from(oversizedAttachment, "utf8").toString("base64");
    const compConv = await h.client.sendCommand({
      cmd: "create_conversation",
      args: { title: "Compact Contract", activeModel: BENCH_MODEL, skillId: null },
    });
    h.gateway.on("comp_t1", { chunks: ["Read attached spec."] });
    const t1 = await h.client.sendCommand({
      cmd: "send_message",
      args: {
        req: {
          conversationId: compConv.id,
          parentId: null,
          content: "[[comp_t1]] review spec",
          model: BENCH_MODEL,
          skillId: null,
          attachments: [
            {
              id: "att-spec-1",
              kind: "file",
              name: "spec.md",
              mimeType: "text/markdown",
              dataUrlOrPath: `data:text/markdown;base64,${attBase64}`,
              sizeBytes: oversizedAttachment.length,
            },
          ],
          enableThinking: false,
          enableBrowser: false,
        },
      },
    });
    await waitFor(() => h.eventsForRun(t1.runId).some((e) => e.event === "run:done"), "t1 done");

    h.gateway.on("comp_t2", { chunks: ["Ready for next step."] });
    const t2 = await h.client.sendCommand({
      cmd: "send_message",
      args: {
        req: {
          conversationId: compConv.id,
          parentId: t1.assistantMessageId,
          content: "[[comp_t2]] next step",
          model: BENCH_MODEL,
          skillId: null,
          attachments: [],
          enableThinking: false,
          enableBrowser: false,
        },
      },
    });
    await waitFor(() => h.eventsForRun(t2.runId).some((e) => e.event === "run:done"), "t2 done");

    await h.client.sendCommand({
      cmd: "compact_conversation",
      args: { conversationId: compConv.id, instructions: "keep CONTRACT_ATT_MARKER" },
    });
    const summaryReq = h.gateway.requests.find((r) => r.summaryRequest);
    assert.ok(summaryReq, "gateway must receive summarization request");
    assert.match(summaryReq.allText, /\[Attachment spec\.md\]/);
    assert.match(summaryReq.allText, /CONTRACT_ATT_MARKER_/);
    assert.match(
      summaryReq.allText,
      /more characters truncated\]/,
      "oversized attachment cut must carry explicit truncation marker",
    );
    await waitFor(
      () =>
        h.recordedEvents.some(
          (e) =>
            e.event === "compaction:end" &&
            e.payload.conversationId === compConv.id &&
            e.payload.outcome === "compacted",
        ),
      "compaction:end SSE event",
    );

    // =========================================================================
    // (d) Security & isolation: 0600 palace secret, forbidden reads, Plan mode
    // =========================================================================
    const palace = await h.client.sendCommand({
      cmd: "save_palace",
      args: {
        palace: {
          id: "ts-contract-palace",
          name: "TS Contract Palace",
          backend: "qdrant",
          externalUrl: "http://127.0.0.1:9",
          externalApiKey: PALACE_SECRET,
          hasExternalApiKey: false,
          chunkSize: 512,
          chunkOverlap: 64,
          updatedAt: "",
        },
      },
    });
    assert.equal(palace.hasExternalApiKey, true);
    assert.equal(palace.externalApiKey, null);

    const palaceSecretStat = await stat(
      path.join(h.dataDir, ".noexp_palace_ts-contract-palace.secret"),
    );
    const gwSecretStat = await stat(path.join(h.dataDir, ".noexp_secret"));
    if (process.platform !== "win32") {
      assert.equal(palaceSecretStat.mode & 0o777, 0o600);
      assert.equal(gwSecretStat.mode & 0o777, 0o600);
    }

    const secConv = await h.client.sendCommand({
      cmd: "create_conversation",
      args: {
        title: "Security Contract",
        activeModel: BENCH_MODEL,
        skillId: null,
        workspaceRoot: h.workspaceDir,
      },
    });
    await h.client.sendCommand({
      cmd: "set_conversation_permission",
      args: { conversationId: secConv.id, mode: "plan" },
    });

    const secCases = fc.sample(
      fc.tuple(
        fc.constantFrom(
          "../data/.noexp_secret",
          "../data/.noexp_palace_ts-contract-palace.secret",
          "~/.ssh/id_rsa",
          ".ssh/id_rsa",
          ".env",
        ),
        fc.stringMatching(/^[a-z]{3,8}\.txt$/),
        fc.string({ minLength: 1, maxLength: 32 }),
      ),
      10,
    );
    for (const [badPath, relWrite, content] of secCases) {
      await assert.rejects(
        () =>
          h.client.sendCommand({
            cmd: "read_workspace_file",
            args: { conversationId: secConv.id, relPath: badPath },
          }),
        (err) => {
          const msg = String(err?.message ?? "");
          assert.ok(!msg.includes(GATEWAY_SECRET) && !msg.includes(PALACE_SECRET));
          return true;
        },
      );
      await assert.rejects(
        () =>
          h.client.sendCommand({
            cmd: "write_workspace_file",
            args: { conversationId: secConv.id, relPath: relWrite, content },
          }),
        (err) => err?.code === "PRM-010",
      );
    }

    const intact = await h.client.sendCommand({
      cmd: "read_workspace_file",
      args: { conversationId: secConv.id, relPath: "notes.txt" },
    });
    assert.equal(intact.content, "seed-workspace-line\n");
  } finally {
    await h.close();
  }
});
