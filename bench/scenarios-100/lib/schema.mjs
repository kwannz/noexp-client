// 职责：定义百场景登记与结果契约，阻止重复编号和空证据通过。
// 边界与依赖：纯数据校验，不替代任何产品实现或执行场景。
// 核心不变量：十组各十项，状态、指标与验证边界必须明确。
import assert from "node:assert/strict";

export const statuses = ["PASS", "PASS_LOCAL_CONTRACT", "FAIL", "SKIP_ENV"];
export function scenario(id, title, benchmarkPeer, surface, run) {
  return { id, group: `G${Math.ceil(Number(id.slice(1)) / 10)}`, title, benchmarkPeer, surface, run };
}
export function validateRegistry(scenarios) {
  assert.equal(scenarios.length, 100, "exactly 100 scenarios required");
  const operations = new Set();
  scenarios.forEach((row, index) => {
    assert.equal(row.id, `S${String(index + 1).padStart(3, "0")}`);
    assert.equal(row.group, `G${Math.floor(index / 10) + 1}`);
    assert.equal(typeof row.run, "function");
    assert.ok(row.title && !operations.has(row.title), "scenario titles must be distinct");
    operations.add(row.title);
  });
}
export function validateResult(row) {
  assert.match(row.id, /^S(?:0[0-9][0-9]|100)$/);
  assert.ok(Number(row.id.slice(1)) > 0);
  assert.equal(row.group, `G${Math.ceil(Number(row.id.slice(1)) / 10)}`);
  assert.ok(["Cursor", "Codex", "CREAO.ai", "All"].includes(row.benchmarkPeer));
  assert.ok(["WebUI", "CLI", "RPC", "HTTP_API", "PTY", "PiKernel", "Security", "Package"].includes(row.surface));
  assert.ok(statuses.includes(row.status));
  assert.ok(Number.isFinite(row.durationMs) && row.durationMs >= 0);
  assert.ok(row.title?.trim() && row.evidence?.trim(), "every result needs evidence");
  assert.ok(row.metrics && !Array.isArray(row.metrics));
  for (const value of Object.values(row.metrics)) {
    assert.ok(["number", "string", "boolean"].includes(typeof value));
    if (typeof value === "number") assert.ok(Number.isFinite(value));
  }
  if (row.status === "FAIL") assert.ok(row.error?.trim());
  return row;
}

export function parseOptions(args) {
  const options = { groups: [], only: [], json: false, failFast: false };
  for (let i = 0; i < args.length; i++) {
    const [flag, inline] = args[i].split("=", 2);
    if (flag === "--json") options.json = true;
    else if (flag === "--fail-fast") options.failFast = true;
    else if (flag === "--group" || flag === "--only") {
      const value = inline ?? args[++i];
      assert.ok(value && !value.startsWith("--"), `${flag} requires a value`);
      const values = value.split(",");
      const valid = flag === "--group" ? /^G(?:[1-9]|10)$/ : /^S(?:00[1-9]|0[1-9][0-9]|100)$/;
      assert.ok(values.every(item => valid.test(item)), `invalid ${flag}: ${value}`);
      options[flag === "--group" ? "groups" : "only"].push(...values);
    } else throw new Error(`Unknown argument ${args[i]}`);
  }
  return options;
}
