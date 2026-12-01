#!/usr/bin/env node
/**
 * Real zero-dependency Node MCP stdio plugin exercising M15 protocol & lifecycle features:
 *   - Multi-page `tools/list` via `nextCursor`
 *   - Non-blocking concurrent `tools/call` (`echo_text`, `slow_work`)
 *   - `notifications/cancelled` handling (both cooperative and unresponsive modes)
 *   - `result.isError: true` (`fail_tool`)
 *   - `stderr` logging and server-initiated `notifications/progress`
 *   - Protocol anomaly / crash modes for real-process fault-injection testing
 */
import readline from "node:readline";

const PAGE_1_TOOLS = [
  {
    name: "echo_text",
    description: "Echoes text with optional non-blocking delay, stderr output, and progress notification.",
    inputSchema: {
      type: "object",
      properties: {
        text: { type: "string" },
        delayMs: { type: "number" },
        emitStderr: { type: "string" },
        emitProgress: { type: "boolean" },
      },
      required: ["text"],
    },
  },
  {
    name: "slow_work",
    description: "Simulates long-running work; responds to notifications/cancelled unless ignoreCancel is true.",
    inputSchema: {
      type: "object",
      properties: {
        delayMs: { type: "number" },
        ignoreCancel: { type: "boolean" },
      },
    },
  },
];

const PAGE_2_TOOLS = [
  {
    name: "fail_tool",
    description: "Returns an MCP tool result with isError=true.",
    inputSchema: {
      type: "object",
      properties: {
        message: { type: "string" },
      },
    },
  },
  {
    name: "protocol_anomaly",
    description: "Exercises real-process protocol error paths (duplicate_id, unknown_id, malformed_json, crash_mid_call).",
    inputSchema: {
      type: "object",
      properties: {
        mode: { type: "string" },
      },
      required: ["mode"],
    },
  },
];

const inFlight = new Map();

function send(msg) {
  process.stdout.write(`${JSON.stringify(msg)}\n`);
}

function handleToolsList(id, params) {
  const cursor = params?.cursor ?? null;
  if (!cursor) {
    send({
      jsonrpc: "2.0",
      id,
      result: { tools: PAGE_1_TOOLS, nextCursor: "page-2" },
    });
    return;
  }
  if (cursor === "page-2") {
    send({
      jsonrpc: "2.0",
      id,
      result: { tools: PAGE_2_TOOLS },
    });
    return;
  }
  send({
    jsonrpc: "2.0",
    id,
    error: { code: -32602, message: `Unknown cursor: ${String(cursor)}` },
  });
}

function handleToolsCall(id, params) {
  const name = params?.name;
  const args = params?.arguments ?? {};

  if (name === "echo_text") {
    if (typeof args.emitStderr === "string" && args.emitStderr.length > 0) {
      process.stderr.write(`${args.emitStderr}\n`);
    }
    if (args.emitProgress === true) {
      send({
        jsonrpc: "2.0",
        method: "notifications/progress",
        params: { progressToken: `tok-${id}`, progress: 50, total: 100 },
      });
    }
    const delayMs = Number.isFinite(Number(args.delayMs)) ? Math.max(0, Number(args.delayMs)) : 0;
    const finish = () => {
      inFlight.delete(id);
      const payload = {
        echo: String(args.text ?? ""),
        pid: process.pid,
        delayMs,
      };
      send({
        jsonrpc: "2.0",
        id,
        result: {
          content: [{ type: "text", text: JSON.stringify(payload) }],
          isError: false,
        },
      });
    };
    if (delayMs > 0) {
      const timer = setTimeout(finish, delayMs);
      inFlight.set(id, { timer, ignoreCancel: false });
    } else {
      finish();
    }
    return;
  }

  if (name === "slow_work") {
    const delayMs = Number.isFinite(Number(args.delayMs)) ? Math.max(10, Number(args.delayMs)) : 5000;
    const ignoreCancel = args.ignoreCancel === true;
    const timer = setTimeout(() => {
      inFlight.delete(id);
      send({
        jsonrpc: "2.0",
        id,
        result: {
          content: [{ type: "text", text: JSON.stringify({ completed: true, pid: process.pid }) }],
          isError: false,
        },
      });
    }, delayMs);
    inFlight.set(id, { timer, ignoreCancel });
    return;
  }

  if (name === "fail_tool") {
    const message = typeof args.message === "string" && args.message.length > 0
      ? args.message
      : "Tool execution reported failure";
    send({
      jsonrpc: "2.0",
      id,
      result: {
        content: [{ type: "text", text: message }],
        isError: true,
      },
    });
    return;
  }

  if (name === "protocol_anomaly") {
    const mode = String(args.mode ?? "");
    if (mode === "duplicate_id") {
      const okResult = {
        content: [{ type: "text", text: JSON.stringify({ first: true }) }],
        isError: false,
      };
      send({ jsonrpc: "2.0", id, result: okResult });
      send({ jsonrpc: "2.0", id, result: okResult });
      return;
    }
    if (mode === "unknown_id") {
      send({
        jsonrpc: "2.0",
        id: 999999,
        result: { content: [{ type: "text", text: "rogue" }], isError: false },
      });
      return;
    }
    if (mode === "malformed_json") {
      process.stdout.write("{broken-json-frame\n");
      return;
    }
    if (mode === "crash_mid_call") {
      process.exit(137);
    }
  }

  send({
    jsonrpc: "2.0",
    id,
    result: {
      content: [{ type: "text", text: `Unknown tool: ${String(name)}` }],
      isError: true,
    },
  });
}

const rl = readline.createInterface({
  input: process.stdin,
  crlfDelay: Infinity,
});

rl.on("line", (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch {
    send({
      jsonrpc: "2.0",
      id: null,
      error: { code: -32700, message: "Parse error" },
    });
    return;
  }

  const { id, method, params } = req;
  if (method === "notifications/initialized") {
    return;
  }
  if (method === "notifications/cancelled") {
    const reqId = params?.requestId;
    const entry = inFlight.get(reqId);
    if (entry && !entry.ignoreCancel) {
      clearTimeout(entry.timer);
      inFlight.delete(reqId);
      process.stderr.write(`cancelled:${String(reqId)}\n`);
      send({
        jsonrpc: "2.0",
        id: reqId,
        error: { code: -32800, message: "Request cancelled" },
      });
    }
    return;
  }
  if (method === "initialize") {
    send({
      jsonrpc: "2.0",
      id,
      result: {
        protocolVersion: "2024-11-05",
        capabilities: { tools: {} },
        serverInfo: { name: "mcp-m15-plugin", version: "0.1.0" },
      },
    });
    return;
  }
  if (method === "tools/list") {
    handleToolsList(id, params);
    return;
  }
  if (method === "tools/call") {
    handleToolsCall(id, params);
    return;
  }
  if (id !== undefined && id !== null) {
    send({
      jsonrpc: "2.0",
      id,
      error: { code: -32601, message: `Method not found: ${String(method)}` },
    });
  }
});
