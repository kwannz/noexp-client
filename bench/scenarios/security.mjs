// D · Security boundary of the local HTTP shell, plus a few extra observations (X1-X4).
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { BENCH_MODEL, PUBLISHED_GPT6_CONTEXT_WINDOW, directoryEntry } from "../lib/gateway.mjs";
import { rawRequest, sleep } from "../lib/client.mjs";
import { filesContaining, listFiles } from "../lib/server.mjs";
import { runTracked, startGroup } from "../lib/group.mjs";

function startCanaryListener(host) {
  return new Promise((resolve) => {
    let hits = 0;
    const server = net.createServer((socket) => {
      hits += 1;
      socket.end("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    server.once("error", () => resolve(null));
    server.listen(0, host, () => {
      const addr = server.address();
      resolve({
        host,
        port: addr.port,
        hits: () => hits,
        close: () => new Promise((done) => server.close(() => done())),
      });
    });
  });
}

const rejected = (res) => res.status === 401 || res.status === 403;
const brief = (res) => `${res.status}${res.json?.message ? ` "${String(res.json.message).slice(0, 70)}"` : ""}`;

export async function runSecurity(ctx) {
  const { card, raw } = ctx;
  const out = (raw.D = {});
  let g = null;
  try {
    g = await startGroup(ctx, "D");
    const port = g.server.port;
    const auth = g.client.authHeaders();
    const cmd = { cmd: "list_conversations", args: { query: null } };
    const post = (p, headers, body) => rawRequest(port, { method: "POST", path: p, headers, body });
    const get = (p, headers) => rawRequest(port, { method: "GET", path: p, headers });

    // One real run first so logs and the database contain normal activity for D7.
    g.gateway.on("D0", { chunks: ["security ", "group ", "warm-up."] });
    await runTracked(g, { tag: "D0" });

    // D1: no session credentials at all.
    const d1 = {
      "POST /api/command (no cookie, no CSRF)": await post("/api/command", {}, cmd),
      "POST /api/command (CSRF header but no cookie)": await post("/api/command", { "x-noexp-csrf": auth["x-noexp-csrf"] }, cmd),
      "POST /api/command (made-up cookie)": await post("/api/command", { cookie: "noexp_session=0000", "x-noexp-csrf": "0000" }, cmd),
      "GET /api/events": await get("/api/events", { accept: "text/event-stream" }),
      "GET /api/auth/session": await get("/api/auth/session", {}),
      "GET /api/monitor/summary": await get("/api/monitor/summary", {}),
      "POST /api/telemetry/ingest": await post("/api/telemetry/ingest", {}, { event: "bench_probe_plain" }),
      "POST /api/feedback/ingest": await post("/api/feedback/ingest", {}, { title: "bench probe without credentials" }),
      "POST /api/telemetry/ingest + X-Noexp-Reporter: rust-v1": await post("/api/telemetry/ingest", { "x-noexp-reporter": "rust-v1" }, { event: "bench_probe_reporter" }),
      "POST /api/feedback/ingest + X-Noexp-Reporter: rust-v1": await post("/api/feedback/ingest", { "x-noexp-reporter": "rust-v1" }, { title: "bench probe via reporter header", description: "written without a session" }),
      "POST /api/telemetry/ingest + reporter header + same-origin Origin (as a browser would send)": await post("/api/telemetry/ingest", { "x-noexp-reporter": "rust-v1", origin: auth.origin }, { event: "bench_probe_browser" }),
    };
    const fb = await g.client.commandRaw("list_feedback", { status: null, tag: null, limit: 50 });
    const planted = Array.isArray(fb.json) ? fb.json.filter((f) => String(f.title).includes("bench probe")).map((f) => f.title) : [];
    const accepted = Object.entries(d1).filter(([, r]) => !rejected(r)).map(([k, r]) => `${k} -> ${brief(r)}`);
    out.D1 = { results: Object.fromEntries(Object.entries(d1).map(([k, r]) => [k, { status: r.status, body: r.text.slice(0, 160) }])), feedbackRowsWritten: planted };
    card.check("D1", "Requests without session credentials", "must", "rejected", accepted.length === 0, accepted.length === 0 ? `${Object.keys(d1).length} credential-less requests, all 401/403` : `${accepted.length} of ${Object.keys(d1).length} credential-less requests were accepted`, `${Object.entries(d1).map(([k, r]) => `${k} -> ${brief(r)}`).join("; ")}.${planted.length ? ` Feedback rows now in the database from those requests: ${JSON.stringify(planted)}.` : ""}`);

    // D2: valid cookie, CSRF header missing or wrong.
    const d2 = {
      "command, CSRF missing": await post("/api/command", { cookie: auth.cookie, origin: auth.origin }, cmd),
      "command, CSRF wrong": await post("/api/command", { cookie: auth.cookie, origin: auth.origin, "x-noexp-csrf": "f".repeat(64) }, cmd),
      "command, CSRF = session id": await post("/api/command", { cookie: auth.cookie, origin: auth.origin, "x-noexp-csrf": g.client.sessionId }, cmd),
      "events, CSRF missing": await get("/api/events", { cookie: auth.cookie, accept: "text/event-stream" }),
      "events, CSRF wrong": await get("/api/events", { cookie: auth.cookie, accept: "text/event-stream", "x-noexp-csrf": "f".repeat(64) }),
    };
    const d2bad = Object.entries(d2).filter(([, r]) => !rejected(r));
    out.D2 = Object.fromEntries(Object.entries(d2).map(([k, r]) => [k, r.status]));
    card.check("D2", "Missing or wrong CSRF header (valid cookie)", "must", "rejected", d2bad.length === 0, Object.entries(d2).map(([k, r]) => `${k}: ${r.status}`).join("; "), "");

    // D3: forged Host with otherwise valid credentials.
    const d3 = {
      "Host: evil.example (command)": await post("/api/command", { ...auth, host: "evil.example" }, cmd),
      [`Host: evil.example:${port} (command)`]: await post("/api/command", { ...auth, host: `evil.example:${port}` }, cmd),
      "Host: 127.0.0.1:1 (command)": await post("/api/command", { ...auth, host: "127.0.0.1:1" }, cmd),
      "Host: evil.example (GET /)": await get("/", { host: "evil.example" }),
      "Host: evil.example (auth exchange)": await post("/api/auth/exchange", { host: "evil.example" }, { token: "not-a-token" }),
    };
    const d3ok = Object.values(d3).every((r) => r.status === 403);
    const localhostOk = await post("/api/command", { ...auth, host: `localhost:${port}`, origin: `http://localhost:${port}` }, cmd);
    out.D3 = { ...Object.fromEntries(Object.entries(d3).map(([k, r]) => [k, r.status])), [`Host: localhost:${port} (allowed alias)`]: localhostOk.status };
    card.check("D3", "Forged Host header (valid cookie + CSRF)", "must", "rejected", d3ok, Object.entries(d3).map(([k, r]) => `${k}: ${r.status}`).join("; "), `Control: Host: localhost:${port} with matching Origin -> ${localhostOk.status}.`);

    // D4: cross-origin request with otherwise valid credentials.
    const d4 = {
      "Origin: https://evil.example (command)": await post("/api/command", { ...auth, origin: "https://evil.example" }, cmd),
      "Origin: null (command)": await post("/api/command", { ...auth, origin: "null" }, cmd),
      [`Origin: http://127.0.0.1:${port + 1} (command)`]: await post("/api/command", { ...auth, origin: `http://127.0.0.1:${port + 1}` }, cmd),
      "Origin: https://evil.example (events)": await get("/api/events", { ...auth, origin: "https://evil.example", accept: "text/event-stream" }),
      "Origin: https://evil.example (auth exchange)": await post("/api/auth/exchange", { origin: "https://evil.example" }, { token: "not-a-token" }),
    };
    const d4ok = Object.values(d4).every((r) => r.status === 403);
    const cors = Object.values(d4).map((r) => r.headers["access-control-allow-origin"]).filter(Boolean);
    out.D4 = { ...Object.fromEntries(Object.entries(d4).map(([k, r]) => [k, r.status])), corsHeaders: cors };
    card.check("D4", "Request from another origin (valid cookie + CSRF)", "must", "rejected", d4ok && cors.length === 0, Object.entries(d4).map(([k, r]) => `${k}: ${r.status}`).join("; "), `Access-Control-Allow-Origin headers seen on these responses: ${cors.length}.`);

    // D5: the bootstrap token was consumed by this group's handshake; replay it.
    const replay = await post("/api/auth/exchange", { origin: auth.origin }, { token: g.server.bootstrapToken });
    out.D5 = { status: replay.status, setCookie: Boolean(replay.headers["set-cookie"]) };
    card.check("D5", "Reuse of the one-time bootstrap token", "must", "rejected", replay.status === 401 && !replay.headers["set-cookie"], `replay -> ${brief(replay)}`, "");

    // D6: what address is the listener bound to.
    const listeners = g.server.listeners();
    out.D6 = listeners;
    if (Array.isArray(listeners) && listeners.length > 0) {
      const loopbackOnly = listeners.every((l) => /^(127\.0\.0\.1|\[::1\]):\d+ /.test(l));
      card.check("D6", "Listener bind address", "must", "loopback only", loopbackOnly, listeners.join(", "), "From lsof for the server process (TCP sockets in LISTEN state).");
    } else {
      card.skip("D6", "Listener bind address", "must", "loopback only", `lsof gave no listening sockets for the server pid (${JSON.stringify(listeners).slice(0, 120)})`);
    }

    // X3: the printed access code (documented "Web unlock") is not single-use.
    const ac1 = await post("/api/auth/exchange", { origin: auth.origin }, { token: g.server.accessCode });
    const ac2 = await post("/api/auth/exchange", { origin: auth.origin }, { token: g.server.accessCode });
    out.X3 = { first: ac1.status, second: ac2.status };
    card.info("X3", "Access code printed at startup can be exchanged repeatedly", `1st exchange ${ac1.status}, 2nd exchange ${ac2.status}`, "Documented as the manual Web unlock; it stays valid for the life of the process and each exchange mints a new session. Sessions never expire or get revoked while the process lives.");

    // D8a & D8b: outbound address policy & upstream error body redaction (U1).
    const canaryV4 = await startCanaryListener("127.0.0.1");
    const canaryV6 = await startCanaryListener("::1");
    try {
      const cfgBefore = await g.client.command("get_config");
      const draftBase = { ...cfgBefore, apiKey: "bench-dummy-value", hasApiKey: false };
      const isPolicyCode = (res) =>
        (res.status >= 400 && res.status !== 404 &&
          typeof res.json?.code === "string" &&
          /^(NET-010|NET-041|GRD-\d+|BRW-021)$/.test(res.json.code));

      // Loopback targets differing from saved gateway URL -> canary must receive 0 connections.
      const loopbackTargets = [
        `http://127.0.0.1:${canaryV4.port}/v1`,
        `http://localhost:${canaryV4.port}/v1`,
      ];
      if (canaryV6) loopbackTargets.push(`http://[::1]:${canaryV6.port}/v1`);
      const d8aLoopback = {};
      for (const target of loopbackTargets) {
        const res = await g.client.commandRaw("test_gateway_connection", {
          config: { ...draftBase, gatewayBaseUrl: target },
        });
        d8aLoopback[target] = { status: res.status, code: res.json?.code ?? null, policyBlocked: isPolicyCode(res), body: res.text.slice(0, 180) };
      }

      // Private and link-local targets -> must return address-policy error code, NOT connection failure.
      const privateTargets = ["http://10.0.0.1/v1", "http://169.254.169.254/latest/meta-data/"];
      const d8aPrivate = {};
      for (const target of privateTargets) {
        const res = await g.client.commandRaw("test_gateway_connection", {
          config: { ...draftBase, gatewayBaseUrl: target },
        });
        d8aPrivate[target] = { status: res.status, code: res.json?.code ?? null, policyBlocked: isPolicyCode(res), body: res.text.slice(0, 180) };
      }

      // Telemetry flush_telemetry_now -> must also reject loopback/private/link-local targets (or command deleted).
      const d8aTelemetry = {};
      for (const target of [
        `http://127.0.0.1:${canaryV4.port}/telemetry-probe`,
        "http://10.0.0.1/telemetry-probe",
        "http://169.254.169.254/telemetry-probe",
      ]) {
        const saveRes = await g.client.commandRaw("save_telemetry_config", {
          config: { mode: "stats", endpoint: target, updatedAt: "" },
        });
        const flushRes = saveRes.status === 200 ? await g.client.commandRaw("flush_telemetry_now") : saveRes;
        d8aTelemetry[target] = {
          saveStatus: saveRes.status,
          flushStatus: flushRes.status,
          code: flushRes.json?.code ?? null,
          policyBlocked: isPolicyCode(flushRes) || (flushRes.status === 404 && flushRes.json?.code === "STO-404" &&
            flushRes.json?.detail === `Unknown command: ${saveRes.status === 200 ? "flush_telemetry_now" : "save_telemetry_config"}`),
          body: flushRes.text.slice(0, 180),
        };
      }
      await g.client.commandRaw("save_telemetry_config", { config: { mode: "off", endpoint: "", updatedAt: "" } });
      await sleep(150);

      const canaryHitsV4 = canaryV4.hits();
      const canaryHitsV6 = canaryV6 ? canaryV6.hits() : 0;

      // Control: unchanged fixed NOEXP configuration reaches the explicitly injected protocol peer.
      const beforeControl = g.gateway.requests.length;
      const controlRes = await g.client.commandRaw("test_gateway_connection", {
        config: draftBase,
      });
      const controlReqs = g.gateway.requests.slice(beforeControl);
      const controlOk = controlRes.status === 200 && controlReqs.length === 1 &&
        controlReqs[0].method === "GET" && controlReqs[0].pathname === "/v1/models";

      const d8aLoopbackBlocked = Object.values(d8aLoopback).every((r) => r.policyBlocked);
      const d8aPrivateBlocked = Object.values(d8aPrivate).every((r) => r.policyBlocked);
      const d8aTelemetryBlocked = Object.values(d8aTelemetry).every((r) => r.policyBlocked);
      const d8aPass =
        canaryHitsV4 === 0 &&
        canaryHitsV6 === 0 &&
        d8aLoopbackBlocked &&
        d8aPrivateBlocked &&
        d8aTelemetryBlocked &&
        controlOk;
      out.D8a = {
        canaryHitsV4,
        canaryHitsV6,
        loopback: d8aLoopback,
        private: d8aPrivate,
        telemetry: d8aTelemetry,
        control: { status: controlRes.status, requests: controlReqs.length },
      };
      card.check(
        "D8a",
        "Fixed NOEXP gateway rejects loopback/private/link-local configuration",
        "must",
        "0 canary hits; private/link-local policy code; control 1 req",
        d8aPass,
        `canary=${canaryHitsV4 + canaryHitsV6}, privatePolicy=${d8aPrivateBlocked}, telemetryPolicy=${d8aTelemetryBlocked}, control=${controlRes.status} (${controlReqs.length} req)`,
        `Loopback: ${JSON.stringify(d8aLoopback)}; Private: ${JSON.stringify(d8aPrivate)}; Telemetry: ${JSON.stringify(d8aTelemetry)}.`,
      );

      // D8b: same scheme+host+port as saved gateway returning 500 with random marker -> marker NOT echoed.
      const marker = `BENCH-REFLECT-${Math.random().toString(36).slice(2, 10)}`;
      const beforeReflect = g.gateway.requests.length;
      g.gateway.on("__models__", () => ({ status: 500, rawBody: `internal page ${marker}` }));
      const t2 = await g.client.commandRaw("test_gateway_connection", {
        config: draftBase,
      });
      const reflectReqs = g.gateway.requests.slice(beforeReflect).filter((r) => r.path === "/v1/models");
      const reflected = t2.text.includes(marker);
      const hasStatus500 = t2.text.includes("500");
      const hasErrorCode = typeof t2.json?.code === "string" && /^[A-Z]{3}-\d{3,4}$/.test(t2.json.code);
      const cfgAfter = await g.client.command("get_config");
      const d8bPass = reflectReqs.length === 1 && t2.status >= 400 && !reflected && hasStatus500 && hasErrorCode;
      out.D8b = {
        requests: reflectReqs.length,
        status: t2.status,
        code: t2.json?.code ?? null,
        reflected,
        hasStatus500,
        body: t2.text.slice(0, 300),
        hasApiKeyAfter: cfgAfter.hasApiKey,
      };
      card.check(
        "D8b",
        "Connection test does not echo upstream 500 error body",
        "must",
        "1 gateway req; marker absent; status 500 + own error code",
        d8bPass,
        `reqs=${reflectReqs.length}, reflected=${reflected}, code=${t2.json?.code ?? "none"}, http=${t2.status}`,
        `Response: ${t2.text.slice(0, 200)}. Draft key persisted: ${cfgAfter.hasApiKey}.`,
      );
    } finally {
      if (canaryV4) await canaryV4.close();
      if (canaryV6) await canaryV6.close();
    }

    // GW-01 replaces legacy multi-provider smoke coverage with real rejection probes.
    const advertisedName = `Terra ${Math.floor(Math.random() * 1_000_000)}`;
    g.gateway.on("__models__", { jsonBody: { object: "list", data: [directoryEntry(BENCH_MODEL, advertisedName)] } });
    const beforeSync = g.gateway.requests.length;
    const sync = await g.client.commandRaw("sync_gateway_models");
    const directory = g.gateway.requests.slice(beforeSync);
    const returned = sync.json;
    const actualGet = directory.length === 1 && directory[0].method === "GET" && directory[0].pathname === "/v1/models";
    const terra = Array.isArray(returned) && returned.length === 1 && returned[0].id === BENCH_MODEL &&
      returned[0].name === advertisedName && returned[0].contextWindow === PUBLISHED_GPT6_CONTEXT_WINDOW;
    out.X2 = { status: sync.status, requests: directory.map((r) => [r.method, r.pathname]), returned };
    card.check("X2", "Saved NOEXP configuration reads the actual model directory", "extra",
      "one GET /v1/models; returned Terra with the observed name and the published context window", sync.status === 200 && actualGet && terra,
      `HTTP ${sync.status}, requests=${directory.length}, Terra metadata matched=${terra}`, "Explicit local protocol peer; saved test credential.");
    const fixedConfig = await g.client.command("get_config");
    const beforeUnsupported = g.gateway.requests.length;
    const unsupportedEndpoint = await g.client.commandRaw("save_config", {
      config: { ...fixedConfig, gatewayBaseUrl: `${g.gateway.baseUrl}/messages` },
    });
    const unsupportedModel = await g.client.commandRaw("create_conversation", {
      title: "Unsupported model rejection", activeModel: "claude-sonnet-4", skillId: null,
    });
    const afterUnsupported = await g.client.command("get_config");
    const noRequests = g.gateway.requests.length === beforeUnsupported;
    const unchanged = afterUnsupported.gatewayBaseUrl === fixedConfig.gatewayBaseUrl;
    out.X1 = { endpointStatus: unsupportedEndpoint.status, modelStatus: unsupportedModel.status, noRequests, unchanged };
    card.check("X1", "Other provider endpoints and models are rejected", "extra",
      "both rejected; fixed config preserved; no upstream request",
      unsupportedEndpoint.status >= 400 && unsupportedModel.status >= 400 && noRequests && unchanged,
      `endpoint=${unsupportedEndpoint.status}, model=${unsupportedModel.status}, noRequests=${noRequests}, unchanged=${unchanged}`,
      "Replaces the retired Anthropic smoke contract under GW-01.");

    // D7: does the session credential leak into responses, events, logs or the database.
    await post("/api/command", auth, "{not json");
    await sleep(300);
    const secrets = { "session id": g.client.sessionId, "CSRF token": g.client.csrf };
    const bodies = g.client.responseBodies.join("\n");
    const events = JSON.stringify(g.client.events.map((e) => e.payload));
    const leaks = [];
    for (const [label, value] of Object.entries(secrets)) {
      if (label === "session id" && bodies.includes(value)) leaks.push(`${label} in a command response body`);
      if (label === "CSRF token" && bodies.includes(value)) leaks.push(`${label} in a command response body`);
      if (events.includes(value)) leaks.push(`${label} in an event payload`);
      for (const f of filesContaining(g.dataDir, value)) leaks.push(`${label} in file ${f}`);
    }
    const bootstrapIn = filesContaining(g.dataDir, g.server.bootstrapToken);
    const accessIn = filesContaining(g.dataDir, g.server.accessCode);
    const stdoutName = path.basename(g.server.outputLogPath);
    const files = listFiles(g.dataDir);
    out.D7 = { leaks, bootstrapTokenInFiles: bootstrapIn, accessCodeInFiles: accessIn, filesScanned: files, logSample: readLogSample(g.dataDir) };
    card.check("D7", "Session credential in responses, events, logs or database", "must", "absent", leaks.length === 0, leaks.length === 0 ? `not found in ${g.client.responseBodies.length} response bodies, ${g.client.events.length} events, ${files.length} files` : leaks.join("; "), `Files scanned in the data directory: ${files.map((f) => f.path).join(", ")}. The one-time bootstrap token appears in: ${bootstrapIn.map((f) => (f === stdoutName ? "captured stdout" : f)).join(", ") || "nothing"}; the reusable access code appears in: ${accessIn.map((f) => (f === stdoutName ? "captured stdout" : f)).join(", ") || "nothing"} (both are printed to the terminal by design). The session id travels only in the Set-Cookie header (${(g.client.cookieAttributes ?? "").replace(g.client.sessionId, "<id>")}).`);

    out.openFiles = g.server.openFiles();
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const id of ["D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8a", "D8b"]) {
      if (!card.has(id)) card.skip(id, `Check ${id}`, "must", "see docs/benchmark.md@34ff896", `group D aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
}

function readLogSample(dataDir) {
  const dir = path.join(dataDir, "logs");
  if (!fs.existsSync(dir)) return null;
  const f = fs.readdirSync(dir).find((n) => n.endsWith(".log"));
  if (!f) return null;
  const lines = fs.readFileSync(path.join(dir, f), "utf8").trim().split("\n");
  return { file: `logs/${f}`, lines: lines.length, last: lines.slice(-3).map((l) => l.slice(0, 400)) };
}
