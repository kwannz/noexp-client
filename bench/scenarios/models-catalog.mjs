// M · Dynamic Gateway Model Catalog truthfulness (docs/repair-plan.md 4.5 & docs/benchmark.md:179).
// M1: Verifies that `list_models` and `sync_gateway_models` strictly mirror live gateway `/v1/models`
//     responses, update immediately when gateway models change, and return empty / unavailable error
//     when unconfigured, returning HTTP 500, or unreachable — NEVER fabricating 5 hardcoded models.
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ShellClient, pointAtGateway } from "../lib/client.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";

async function createDynamicModelsGateway() {
  let state = {
    status: 200,
    models: [
      { id: "m-alpha", owned_by: "bench" },
      { id: "m-beta", owned_by: "bench" },
    ],
  };
  const openSockets = new Set();
  const server = http.createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    if (req.method === "GET" && url.pathname.endsWith("/models")) {
      if (state.status !== 200) {
        res.writeHead(state.status, { "content-type": "text/plain" });
        res.end(`upstream error ${state.status}`);
        return;
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          object: "list",
          data: state.models.map((m) => ({
            id: m.id,
            object: "model",
            owned_by: m.owned_by ?? "bench",
          })),
        }),
      );
      return;
    }
    res.writeHead(404, { "content-type": "text/plain" });
    res.end("not found");
  });
  server.on("connection", (sock) => {
    openSockets.add(sock);
    sock.on("close", () => openSockets.delete(sock));
  });
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const port = server.address().port;
  return {
    port,
    baseUrl: `http://127.0.0.1:${port}/v1`,
    setModels(models) {
      state = { status: 200, models };
    },
    setStatus(status) {
      state = { status, models: [] };
    },
    async close() {
      for (const s of openSockets) s.destroy();
      await new Promise((r) => server.close(r));
    },
  };
}

const sameIds = (arr, expected) =>
  Array.isArray(arr) &&
  arr.length === expected.length &&
  arr.every((item, idx) => item?.id === expected[idx]);

export async function runModelsCatalog(ctx) {
  const { card, raw } = ctx;
  const out = (raw.M = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-M");
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir });
    client = new ShellClient(server.port);
    const ex = await client.exchange(server.bootstrapToken);
    if (ex.status !== 200) {
      throw new Error(`bootstrap exchange failed: HTTP ${ex.status}`);
    }

    // 1. Unconfigured gateway: list_models returns empty array [], sync_gateway_models returns error
    const uncfgList = await client.commandRaw("list_models");
    const uncfgSync = await client.commandRaw("sync_gateway_models");
    const uncfgOk =
      uncfgList.status === 200 &&
      Array.isArray(uncfgList.json) &&
      uncfgList.json.length === 0 &&
      uncfgSync.status >= 400;

    // 2. Live gateway serving [m-alpha, m-beta]
    gateway = await createDynamicModelsGateway();
    await pointAtGateway(client, gateway.baseUrl);
    const liveList1 = await client.commandRaw("list_models");
    const liveSync1 = await client.commandRaw("sync_gateway_models");
    const phase1Ok =
      liveList1.status === 200 &&
      sameIds(liveList1.json, ["m-alpha", "m-beta"]) &&
      liveSync1.status === 200 &&
      sameIds(liveSync1.json, ["m-alpha", "m-beta"]);

    // 3. Gateway dynamically updates /v1/models to [m-gamma]
    gateway.setModels([{ id: "m-gamma", owned_by: "bench" }]);
    const liveList2 = await client.commandRaw("list_models");
    const liveSync2 = await client.commandRaw("sync_gateway_models");
    const phase2Ok =
      liveList2.status === 200 &&
      sameIds(liveList2.json, ["m-gamma"]) &&
      liveSync2.status === 200 &&
      sameIds(liveSync2.json, ["m-gamma"]);

    // 4. Gateway returns HTTP 500 -> unavailable error, NEVER 5 hardcoded defaults
    gateway.setStatus(500);
    const err500List = await client.commandRaw("list_models");
    const err500Sync = await client.commandRaw("sync_gateway_models");
    const phase3Ok =
      err500List.status >= 400 &&
      !Array.isArray(err500List.json) &&
      err500Sync.status >= 400 &&
      !Array.isArray(err500Sync.json);

    // 5. Gateway unreachable (closed) -> unavailable error, NEVER 5 hardcoded defaults
    await gateway.close();
    gateway = null;
    const downList = await client.commandRaw("list_models");
    const downSync = await client.commandRaw("sync_gateway_models");
    const phase4Ok =
      downList.status >= 400 &&
      !Array.isArray(downList.json) &&
      downSync.status >= 400 &&
      !Array.isArray(downSync.json);

    const passed = uncfgOk && phase1Ok && phase2Ok && phase3Ok && phase4Ok;
    out.M1 = {
      uncfgListStatus: uncfgList.status,
      uncfgListCount: Array.isArray(uncfgList.json) ? uncfgList.json.length : null,
      uncfgSyncStatus: uncfgSync.status,
      phase1Ids: Array.isArray(liveList1.json) ? liveList1.json.map((m) => m.id) : liveList1.text.slice(0, 120),
      phase2Ids: Array.isArray(liveList2.json) ? liveList2.json.map((m) => m.id) : liveList2.text.slice(0, 120),
      err500ListStatus: err500List.status,
      err500SyncStatus: err500Sync.status,
      downListStatus: downList.status,
      downSyncStatus: downSync.status,
    };

    card.check(
      "M1",
      "Model list strictly follows live gateway /v1/models and reports unavailable on failure",
      "scored",
      "empty when unconfigured; matches [m-alpha,m-beta] -> [m-gamma]; errors on 500/unreachable without static defaults",
      passed,
      `uncfg=${uncfgOk} live1=${phase1Ok} live2=${phase2Ok} http500=${phase3Ok} unreachable=${phase4Ok}`,
      `unconfigured: list HTTP ${uncfgList.status} (${out.M1.uncfgListCount} models), sync HTTP ${uncfgSync.status}; phase1: ${JSON.stringify(out.M1.phase1Ids)}; phase2: ${JSON.stringify(out.M1.phase2Ids)}; HTTP 500: list ${err500List.status} / sync ${err500Sync.status}; unreachable: list ${downList.status} / sync ${downSync.status}.`,
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("M1")) {
      card.skip("M1", "Model list strictly follows live gateway /v1/models", "scored", "see docs/benchmark.md", `group M aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (gateway) await gateway.close();
    if (client) client.close();
    if (server) await server.stop();
  }
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const binary = path.join(repo, "target", "debug", process.platform === "win32" ? "server.exe" : "server");
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-m1-"));
  const card = new Scorecard();
  const raw = {};
  try {
    await runModelsCatalog({ repo, binary, distDir, tmpRoot, card, raw });
    for (const r of card.rows) {
      process.stdout.write(`${r.status.padEnd(4)} ${r.id.padEnd(4)} ${r.name} — ${r.measured}\n  ${r.detail}\n`);
    }
    const failed = card.rows.some((r) => r.status !== "PASS");
    process.exitCode = failed ? 1 : 0;
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
