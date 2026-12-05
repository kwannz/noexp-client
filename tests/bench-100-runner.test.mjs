// 职责：验证百场景入口的选择器、登记完整性和诚实结果约束。
// 边界与依赖：运行真实登记器与参数解析，不代替产品场景或读取用户配置。
// 核心不变量：漏号、重复、空证据、非法状态和非有限指标必须拒绝。
import assert from "node:assert/strict";
import test from "node:test";
import { scenarios } from "../bench/scenarios-100/registry.mjs";
import { parseOptions, validateRegistry, validateResult } from "../bench/scenarios-100/lib/schema.mjs";

test("BENCH-100-01 registry has ten distinct scenarios per group and refuses omissions", () => {
  validateRegistry(scenarios);
  assert.throws(() => validateRegistry(scenarios.slice(1)));
  const duplicate = [...scenarios]; duplicate[1] = duplicate[0];
  assert.throws(() => validateRegistry(duplicate));
});
test("BENCH-100-01 selectors accept both documented spellings and reject silent empty runs", () => {
  assert.deepEqual(parseOptions(["--group", "G1,G10", "--only=S001,S100", "--json", "--fail-fast"]),
    { groups: ["G1", "G10"], only: ["S001", "S100"], json: true, failFast: true });
  for (const args of [["--group"], ["--group=G11"], ["--only=S000"], ["--only=S1"], ["--wat"]]) {
    assert.throws(() => parseOptions(args));
  }
});
test("BENCH-100-01 result validation rejects unsupported evidence and invalid measurements", () => {
  const row = { ...scenarios[0], durationMs: 12, status: "PASS_LOCAL_CONTRACT", metrics: { requests: 1 }, evidence: "observed HTTP exchange" };
  delete row.run;
  validateResult(row);
  for (const changes of [{ evidence: "" }, { status: "UNTESTED" }, { metrics: { ms: NaN } }, { durationMs: -1 }, { status: "FAIL" }]) {
    assert.throws(() => validateResult({ ...row, ...changes }));
  }
});
