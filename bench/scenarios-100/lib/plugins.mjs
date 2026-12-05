// 职责：用实际 MCP 插件与真实 pi 验证传输、未知工具和篡改拒绝。
// 边界与依赖：stdio 复用演示插件；HTTP 是提供实际加法能力的环回 MCP 服务。
// 核心不变量：只有真实初始化、发现和工具往返成功才通过，篡改不能继续执行。
import assert from "node:assert/strict";
import http from "node:http";
import { copyFile, appendFile, readdir } from "node:fs/promises";
import path from "node:path";
import { withApp, repo } from "../../app-eval/fixture.mjs";
import { toolTurn, APPROVE_ONCE } from "../../lib/tools.mjs";
import { record } from "./execution.mjs";

async function register(app, manifest) {
  await app.client.command("register_plugin_manifest", { manifest });
  const discovery = await app.client.command("approve_plugin_start", { pluginId: manifest.id });
  await app.client.command("enable_plugin_tools", { pluginId: manifest.id });
  return discovery;
}
export async function httpMcp(ctx, failureMode = null) {
  return withApp(ctx.id, async app => {
    const methods = [];
    let stall = false, closing, challenge = false;
    const server = http.createServer(async (req, res) => {
      if (challenge) { res.writeHead(401, { "www-authenticate": "Bearer" }); res.end(); return; }
      if (req.method !== "POST") { res.writeHead(405); res.end(); return; }
      const chunks = []; for await (const chunk of req) chunks.push(chunk);
      let frame;
      try { frame = JSON.parse(Buffer.concat(chunks).toString()); }
      catch { res.writeHead(400); res.end(); return; }
      methods.push(frame.method);
      if (stall && frame.method === "tools/call") return;
      if (!Object.hasOwn(frame, "id")) { res.writeHead(202); res.end(); return; }
      let result, error;
      if (frame.method === "initialize") result = { protocolVersion: frame.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "bench100-arithmetic", version: "0.1.0" } };
      else if (frame.method === "tools/list") result = { tools: [{ name: "sum_numbers", description: "Add two finite numbers", inputSchema: { type: "object", properties: { a: { type: "number" }, b: { type: "number" } }, required: ["a", "b"] } }] };
      else if (frame.method === "tools/call" && frame.params.name === "sum_numbers") {
        const { a, b } = frame.params.arguments;
        result = { content: [{ type: "text", text: JSON.stringify({ sum: a + b }) }], isError: !Number.isFinite(a) || !Number.isFinite(b) };
      } else if (frame.method === "ping") result = {};
      else error = { code: -32601, message: `Unknown method ${frame.method}` };
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ jsonrpc: "2.0", id: frame.id, ...(error ? { error } : { result }) }));
    });
    await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
    const close = () => closing ??= new Promise(resolve => { server.closeAllConnections(); server.close(resolve); });
    try {
      const manifest = { id: "bench-http", name: "Arithmetic HTTP", version: "0.1.0", description: "Actual loopback MCP arithmetic", command: `http://127.0.0.1:${server.address().port}/mcp`, args: [], entryPath: "", envAllowlist: [], manifestHash: "", entryHash: "" };
      const discovery = await register(app, manifest);
      assert.ok(discovery.tools.some(tool => tool.name === "sum_numbers"));
      await app.client.command("set_plugin_tool_auto_approve", { pluginId: manifest.id, toolName: "sum_numbers", autoApprove: true });
      const chat = await app.client.command("create_conversation", { title: ctx.id });
      const turn = await toolTurn(app, chat.id, ctx.id, [{ name: "mcp__bench_http__sum_numbers", args: { a: 137, b: 29 } }], { onApproval: APPROVE_ONCE });
      assert.ok(methods.includes("initialize") && methods.includes("tools/list") && methods.includes("tools/call"));
      assert.equal(turn.timedOut, false);
      assert.equal(turn.results[0]?.json?.sum, 166, JSON.stringify(turn.results));
      if (!failureMode) {
        challenge = true;
        await app.client.command("register_plugin_manifest", { manifest: { ...manifest, id: "requires-auth" } });
        const denied = await app.client.commandRaw("approve_plugin_start", { pluginId: "requires-auth" });
        assert.ok(denied.status >= 400, "authenticated endpoints cannot acquire ambient credentials");
        assert.match(denied.json.detail, /requires authentication/);
        const files = await readdir(app.dataDir, { recursive: true });
        assert.deepEqual(files.filter(file => /mcp-auth\.json/.test(file)), [], "neither discovery nor execution creates an OAuth credential store");
        return record(ctx, { methods, results: turn.results, authenticationDenied: denied.json }, { calls: methods.filter(m => m === "tools/call").length, authStatus: denied.status });
      }
      if (failureMode === "disconnect") await close();
      else stall = true;
      const failed = await toolTurn(app, chat.id, `${ctx.id}-${failureMode}`, [{ name: "mcp__bench_http__sum_numbers", args: { a: 41, b: 37 } }], { timeoutMs: 120000, onApproval: APPROVE_ONCE });
      await record(ctx, { methods, healthy: turn.results, failureMode, failed });
      assert.equal(failed.timedOut, false, "MCP failure must terminate within the watchdog");
      assert.match(JSON.stringify(failed.results), /error|timed out|timeout|refused|closed|unavailable|not available|not found/i);
      assert.doesNotMatch(JSON.stringify(failed.results), /"sum"\s*:\s*78/);
      return record(ctx, { methods, healthy: turn.results, failureMode, failed }, { elapsedMs: failed.wallMs });
    } finally { await close(); }
  });
}
export async function unknownMcp(ctx) {
  return withApp(ctx.id, async app => {
    const chat = await app.client.command("create_conversation", { title: ctx.id });
    const turn = await toolTurn(app, chat.id, ctx.id, [{ name: "mcp__unknown_server__unknown_tool", args: { text: "must refuse" } }]);
    assert.equal(turn.timedOut, false);
    assert.match(JSON.stringify(turn.results), /not found|unknown|not available|not registered/i);
    return record(ctx, { results: turn.results }, { calls: turn.results.length });
  });
}
export async function tamperedMcp(ctx) {
  return withApp(ctx.id, async app => {
    const entry = path.join(ctx.scratch, "plugin.mjs");
    await copyFile(path.join(repo, "examples/mcp-demo-plugin/server.mjs"), entry);
    const manifest = { id: "bench-tamper", name: "Integrity arithmetic", version: "0.1.0", description: "Integrity test", command: process.execPath, args: [entry], entryPath: entry, envAllowlist: [], manifestHash: "", entryHash: "" };
    await register(app, manifest);
    await appendFile(entry, "\n// altered after approval\n");
    const report = await app.client.command("run_diagnose");
    assert.match(JSON.stringify(report), /PLG-050/);
    const denied = await app.client.commandRaw("approve_plugin_start", { pluginId: manifest.id });
    assert.ok(denied.status >= 400);
    return record(ctx, { diagnosis: report, denied: denied.json }, { deniedStatus: denied.status });
  });
}
