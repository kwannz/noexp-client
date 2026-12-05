// SUB2API-ADAPT-SYNC-01: cross-repository catalog contract. Only the external
// gateway is replaced, over HTTP; the Rust server, SQLite and React renderer run.
import assert from "node:assert/strict";
import test from "node:test";
import http from "node:http";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { connect, pointAtGateway } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

const gatewayRepo = process.env.NOEXP_SUB2API_ROOT;
const snapshotPath = process.env.NOEXP_MODEL_PLAZA_SNAPSHOT;

test("[SUB2API-ADAPT-SYNC-01] live public models reach web pricing and the real client catalog without metadata loss", {
  skip: !gatewayRepo || !snapshotPath ? "Set NOEXP_SUB2API_ROOT and NOEXP_MODEL_PLAZA_SNAPSHOT to the gateway checkout and a fresh public /api/v1/model-plaza response" : false,
  timeout: 180_000,
}, async (t) => {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-model-sync-"));
  await mkdir(".test-cache", { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/model-sync-"));
  let server, client, peer;
  t.after(async () => {
    client?.close();
    await server?.stop();
    if (peer) {
      peer.closeAllConnections();
      await new Promise(resolve => peer.close(resolve));
    }
    await rm(scratch, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  });
  const live = JSON.parse(await readFile(snapshotPath, "utf8")).data;
  assert.ok(live.groups.length > 0);
  const ui = await bundleHarness(bundleDir, "contract", [
    `export { NOEXP_MODELS, NOEXP_IMAGE_MODELS } from ${JSON.stringify(path.join(gatewayRepo, "frontend/src/views/noexpPricing"))};`,
    'export { ModelCommandPalette } from "@/features/models/ModelCommandPalette";',
    'export { I18nProvider } from "@/core/i18n";',
  ]);
  const expectedIds = ui.NOEXP_MODELS.map(model => model.id).sort();
  for (const group of live.groups) {
    assert.deepEqual(group.models.filter(model => !model.name.startsWith("gpt-image-")).map(model => model.name).sort(), expectedIds);
    assert.deepEqual(group.models.filter(model => model.name.startsWith("gpt-image-")).map(model => model.name).sort(), [...ui.NOEXP_IMAGE_MODELS].sort());
  }
  const descriptorDir = path.join(gatewayRepo, "backend/internal/pkg/openai");
  const descriptors = new Map();
  for (const name of await readdir(descriptorDir)) {
    if (name.startsWith("codex_gpt") && name.endsWith(".json")) {
      const descriptor = JSON.parse(await readFile(path.join(descriptorDir, name), "utf8"));
      descriptors.set(descriptor.slug, descriptor);
    }
  }
  let directory = { data: live.groups[0].models.map(model => ({
    id: model.name, owned_by: model.platform, display_name: model.name,
    context_window: descriptors.get(model.name)?.context_window ?? null,
  })) };
  peer = http.createServer((req, res) => {
    assert.equal(req.url, "/v1/models");
    assert.equal(req.headers.authorization, "Bearer loopback-only-bench-token");
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(directory));
  });
  peer.listen(0, "127.0.0.1");
  await once(peer, "listening");
  const distDir = path.join(scratch, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Model sync contract</title>");
  server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "profile"), distDir, gatewayPort: peer.address().port });
  client = await connect(server);
  await pointAtGateway(client, `http://127.0.0.1:${peer.address().port}/v1`);
  const models = await client.command("sync_gateway_models");
  assert.deepEqual(models.map(model => model.id).sort(), expectedIds);
  for (const model of models) {
    assert.equal(model.contextWindow, descriptors.get(model.id)?.context_window ?? null);
    assert.equal(model.isEstimated, model.contextWindow === null);
  }
  const html = renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.ModelCommandPalette, { open: true, models, activeModelId: models[0].id, canChoose: true, catalogStatus: "synced", onSelect() {} })));
  for (const id of expectedIds) assert.ok(html.includes(`data-testid="model-option-${id}"`));
  for (const id of ui.NOEXP_IMAGE_MODELS) assert.ok(!html.includes(`data-testid="model-option-${id}"`));
  directory = { data: [] };
  const empty = await client.commandRaw("sync_gateway_models");
  assert.equal(empty.status, 400);
  assert.equal(empty.json.code, "NET-011");
});
