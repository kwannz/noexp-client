// 职责：用实际 MCP 插件与真实 pi 验证传输、未知工具和篡改拒绝。
// 边界与依赖：stdio 复用演示插件；HTTP 是提供实际加法能力的环回 MCP 服务。
// 核心不变量：只有真实初始化、发现和工具往返成功才通过，篡改不能继续执行。
import assert from "node:assert/strict";
import http from "node:http";
import { copyFile, appendFile } from "node:fs/promises";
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
export async function httpMcp(ctx) {
  return withApp(ctx.id, async app => {
    const methods = [];
    const server = http.createServer(async (req, res) => {
      if (req.method !== "POST") { res.writeHead(405); res.end(); return; }
      const chunks = []; for await (const chunk of req) chunks.push(chunk);
      let frame;
      try { frame = JSON.parse(Buffer.concat(chunks).toString()); }
      catch { res.writeHead(400); res.end(); return; }
      methods.push(frame.method);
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
    try {
      const manifest = { id: "bench-http", name: "Arithmetic HTTP", version: "0.1.0", description: "Actual loopback MCP arithmetic", command: `http://127.0.0.1:${server.address().port}/mcp`, args: [], entryPath: "", envAllowlist: [], manifestHash: "", entryHash: "" };
      const discovery = await register(app, manifest);
      assert.ok(discovery.tools.some(tool => tool.name === "sum_numbers"));
      await app.client.command("set_plugin_tool_auto_approve", { pluginId: manifest.id, toolName: "sum_numbers", autoApprove: true });
      const chat = await app.client.command("create_conversation", { title: ctx.id });
      const turn = await toolTurn(app, chat.id, ctx.id, [{ name: "mcp__bench_http__sum_numbers", args: { a: 137, b: 29 } }], { onApproval: APPROVE_ONCE });
      assert.ok(methods.includes("initialize") && methods.includes("tools/list") && methods.includes("tools/call"));
      assert.match(JSON.stringify(turn.results), /166/);
      return record(ctx, { methods, results: turn.results }, { calls: methods.filter(m => m === "tools/call").length });
    } finally { server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); }
  });
}
export async function unknownMcp(ctx) {
  return withApp(ctx.id, async app => {
    const chat = await app.client.command("create_conversation", { title: ctx.id });
    const turn = await toolTurn(app, chat.id, ctx.id, [{ name: "mcp__unknown_server__unknown_tool", args: { text: "must refuse" } }]);
    assert.equal(turn.timedOut, false);
    assert.match(JSON.stringify(turn.results), /not found|unknown|not available|not registered/i);
    return { ...await record(ctx, { results: turn.results }, { calls: turn.results.length }), status: "PASS_LOCAL_CONTRACT",
      evidence: `${ctx.relative}/observations.json；未知 MCP 工具真实拒绝；断连与超时由既有插件基准另验` };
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
