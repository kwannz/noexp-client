import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

export async function buildServer() {
  const configured = process.env.NOEXP_TEST_GATEWAY_SERVER_BIN ?? process.env.CARGO_BIN_EXE_server;
  if (configured) return configured;
  const { stdout } = await promisify(execFile)("cargo", [
    "build", "--locked", "-p", "server", "--features", "test-gateway", "--bin", "server", "--message-format=json",
  ], { maxBuffer: 16 * 1024 * 1024 });
  const artifacts = stdout.trim().split("\n").map((line) => JSON.parse(line));
  const binary = artifacts.find((item) =>
    item.reason === "compiler-artifact" && item.target.name === "server" && item.executable,
  )?.executable;
  assert.ok(binary, "Cargo must report the server executable that it built");
  return binary;
}
