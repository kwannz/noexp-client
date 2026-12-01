import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const outDir = path.resolve(".test-cache-stage7-plugins");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[6.9] pluginLogic validates manifests, parses JSON drafts, and drives two-step enable states", async () => {
  const {
    createEmptyManifestDraft,
    validateAndBuildManifest,
    parseManifestJsonToDraft,
    resolvePluginPrimaryStep,
    formatQualifiedPluginToolName,
    countAutoApprovedTools,
    isPluginTampered,
  } = await loadTsModule(
    "src/features/plugins/pluginLogic.ts",
    "pluginLogic.mjs",
  );

  // Empty draft fails validation
  const emptyRes = validateAndBuildManifest(createEmptyManifestDraft());
  assert.deepEqual(emptyRes, { ok: false, code: "missing_fields" });

  // Invalid ID with dots/spaces rejected
  const badId = validateAndBuildManifest({
    ...createEmptyManifestDraft(),
    id: "bad.plugin id",
    name: "Bad",
    command: "node",
    entryPath: "server.mjs",
  });
  assert.deepEqual(badId, { ok: false, code: "invalid_id" });

  // Parsing real examples/mcp-demo-plugin/manifest.json builds a valid manifest
  const manifestRaw = await readFile(
    path.resolve("examples/mcp-demo-plugin/manifest.json"),
    "utf8",
  );
  const parsed = parseManifestJsonToDraft(manifestRaw);
  assert.equal(parsed.ok, true);
  const built = validateAndBuildManifest(parsed.draft);
  assert.equal(built.ok, true);
  assert.equal(built.manifest.id, "mcp-demo");
  assert.deepEqual(built.manifest.envAllowlist, ["DEMO_ALLOWED_VAR"]);

  // Two-step primary state resolver
  assert.equal(resolvePluginPrimaryStep("manifest_pending"), "approve_start");
  assert.equal(resolvePluginPrimaryStep("tampered"), "approve_start");
  assert.equal(resolvePluginPrimaryStep("disabled"), "approve_start");
  assert.equal(resolvePluginPrimaryStep("tools_pending"), "enable_tools");
  assert.equal(resolvePluginPrimaryStep("enabled"), "disable");

  assert.equal(
    formatQualifiedPluginToolName("mcp-demo", "echo_text"),
    "plugin__mcp-demo__echo_text",
  );
  assert.equal(
    countAutoApprovedTools({
      manifest: built.manifest,
      status: "enabled",
      tools: [
        {
          pluginId: "mcp-demo",
          name: "echo_text",
          description: "echo",
          inputSchema: {},
          autoApprove: true,
        },
        {
          pluginId: "mcp-demo",
          name: "sum_numbers",
          description: "sum",
          inputSchema: {},
          autoApprove: false,
        },
      ],
      lastError: null,
      updatedAt: "",
    }),
    1,
  );
  assert.equal(
    isPluginTampered({
      manifest: built.manifest,
      status: "tampered",
      tools: [],
      lastError: "changed",
      updatedAt: "",
    }),
    true,
  );
});

test("[6.9] merged plugins.* trilingual dictionary enforces honest trust disclosure and deletes temp stage7PluginsKeys.ts", async () => {
  let tempExists = true;
  try {
    await readFile(path.resolve("src/core/i18n/stage7PluginsKeys.ts"), "utf8");
  } catch {
    tempExists = false;
  }
  assert.equal(tempExists, false, "Temporary stage7PluginsKeys.ts must be deleted after merge");

  const [{ en }, { zhCN }, { zhTW }] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "i18nEnPlugins.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "i18nZhCnPlugins.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "i18nZhTwPlugins.mjs"),
  ]);

  const pluginKeys = Object.keys(en)
    .filter((k) => k.startsWith("plugins."))
    .sort();
  assert.ok(pluginKeys.length >= 45, "Expected merged plugins.* keys");
  assert.deepEqual(
    Object.keys(zhCN).filter((k) => k.startsWith("plugins.")).sort(),
    pluginKeys,
  );
  assert.deepEqual(
    Object.keys(zhTW).filter((k) => k.startsWith("plugins.")).sort(),
    pluginKeys,
  );

  const forbidden = /\b(harness|hitl|offload|prism)\b/i;
  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const key of pluginKeys) {
      const val = dict[key];
      assert.equal(typeof val, "string");
      assert.ok(val.trim().length > 0, `${locale}.${key} must be non-empty`);
      assert.equal(
        forbidden.test(val),
        false,
        `${locale}.${key} must not contain deprecated internal terms: ${val}`,
      );
    }
  }

  // Honest §6.9 trust disclosure in all 3 locales (never claims OS sandbox)
  assert.ok(
    en["plugins.trustWarningTitle"].toLowerCase().includes("trusting its author"),
  );
  assert.ok(
    zhCN["plugins.trustWarningTitle"].includes("启用一个插件等于信任它的作者"),
  );
  assert.ok(
    zhTW["plugins.trustWarningTitle"].includes("啟用一個外掛等於信任它的作者"),
  );
  assert.equal(
    zhCN["plugins.discoveredToolsTitle"].replace("{count}", "2"),
    "提供的工具（2）",
  );
});

test("[6.9] PluginsDrawer wires all 7 plugin IPC commands and renders honest trust disclosure", async () => {
  const src = await readFile(
    path.resolve("src/features/plugins/PluginsDrawer.tsx"),
    "utf8",
  );
  for (const method of [
    "ipc.listPlugins",
    "ipc.registerPluginManifest",
    "ipc.approvePluginStart",
    "ipc.enablePluginTools",
    "ipc.disablePlugin",
    "ipc.deletePlugin",
    "ipc.setPluginToolAutoApprove",
  ]) {
    assert.ok(src.includes(method), `PluginsDrawer must wire ${method}`);
  }
  assert.ok(
    src.includes("plugin-trust-disclosure") &&
      src.includes("trustWarningTitle"),
    "PluginsDrawer must prominently display honest trust disclosure",
  );
});

test("[6.9] examples/mcp-demo-plugin/server.mjs responds to MCP stdio initialize, tools/list, and tools/call", async () => {
  const serverPath = path.resolve("examples/mcp-demo-plugin/server.mjs");
  const child = spawn(process.execPath, [serverPath], {
    stdio: ["pipe", "pipe", "pipe"],
    env: { PATH: process.env.PATH ?? "", DEMO_ALLOWED_VAR: "ok-env" },
  });

  const responses = [];
  let buf = "";
  const donePromise = new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error("MCP demo plugin timed out"));
    }, 5000);

    child.stdout.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      const lines = buf.split("\n");
      buf = lines.pop() ?? "";
      for (const line of lines) {
        if (!line.trim()) continue;
        responses.push(JSON.parse(line));
        if (responses.length === 3) {
          clearTimeout(timer);
          child.kill();
          resolve();
        }
      }
    });

    child.on("error", (err) => {
      clearTimeout(timer);
      reject(err);
    });
  });

  child.stdin.write(
    `${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} })}\n`,
  );
  child.stdin.write(
    `${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized", params: {} })}\n`,
  );
  child.stdin.write(
    `${JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list", params: {} })}\n`,
  );
  child.stdin.write(
    `${JSON.stringify({
      jsonrpc: "2.0",
      id: 3,
      method: "tools/call",
      params: { name: "sum_numbers", arguments: { a: 7, b: 8 } },
    })}\n`,
  );

  await donePromise;
  assert.equal(responses[0].id, 1);
  assert.equal(responses[0].result.serverInfo.name, "mcp-demo-plugin");
  assert.equal(responses[1].id, 2);
  assert.equal(responses[1].result.tools.length, 2);
  assert.equal(responses[2].id, 3);
  assert.deepEqual(JSON.parse(responses[2].result.content[0].text), { sum: 15 });
});
