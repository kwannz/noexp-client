#!/usr/bin/env node
/**
 * Minimal cross-platform zero-dependency MCP stdio demo plugin (Section 6.9).
 * Speaks newline-delimited JSON-RPC 2.0 over stdin/stdout:
 *   - initialize
 *   - notifications/initialized
 *   - tools/list
 *   - tools/call (echo_text, sum_numbers)
 */
import readline from "node:readline";

const TOOLS = [
  {
    name: "echo_text",
    description:
      "Echoes input text and reports allowlisted DEMO_ALLOWED_VAR / blocked DEMO_SECRET_VAR visibility.",
    inputSchema: {
      type: "object",
      properties: {
        text: { type: "string", description: "Text to echo back." },
      },
      required: ["text"],
      additionalProperties: false,
    },
  },
  {
    name: "sum_numbers",
    description: "Adds two finite numbers a and b and returns their exact sum.",
    inputSchema: {
      type: "object",
      properties: {
        a: { type: "number" },
        b: { type: "number" },
      },
      required: ["a", "b"],
      additionalProperties: false,
    },
  },
];

function send(msg) {
  process.stdout.write(`${JSON.stringify(msg)}\n`);
}

function handleCallTool(params) {
  const name = params?.name;
  const args = params?.arguments ?? {};
  if (name === "echo_text") {
    const payload = {
      echo: String(args.text ?? ""),
      allowedEnv: process.env.DEMO_ALLOWED_VAR ?? null,
      secretEnvVisible: Object.prototype.hasOwnProperty.call(
        process.env,
        "DEMO_SECRET_VAR",
      ),
    };
    return {
      content: [{ type: "text", text: JSON.stringify(payload) }],
      isError: false,
    };
  }
  if (name === "sum_numbers") {
    const a = Number(args.a);
    const b = Number(args.b);
    if (!Number.isFinite(a) || !Number.isFinite(b)) {
      return {
        content: [{ type: "text", text: "Invalid numeric inputs" }],
        isError: true,
      };
    }
    return {
      content: [{ type: "text", text: JSON.stringify({ sum: a + b }) }],
      isError: false,
    };
  }
  return {
    content: [{ type: "text", text: `Unknown tool: ${String(name)}` }],
    isError: true,
  };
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
  if (method === "initialize") {
    send({
      jsonrpc: "2.0",
      id,
      result: {
        protocolVersion: "2024-11-05",
        capabilities: { tools: {} },
        serverInfo: { name: "mcp-demo-plugin", version: "0.1.0" },
      },
    });
    return;
  }
  if (method === "tools/list") {
    send({ jsonrpc: "2.0", id, result: { tools: TOOLS } });
    return;
  }
  if (method === "tools/call") {
    send({ jsonrpc: "2.0", id, result: handleCallTool(params) });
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
