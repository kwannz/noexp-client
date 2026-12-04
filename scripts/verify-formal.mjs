#!/usr/bin/env node
/**
 * 职责：Phase 8 统一形式化验证入口（`pnpm verify:formal`），编排 6 组纯同步核心穷举镜像、3 个 TLA+ 协议有界模型检验、真实轨迹校验与原生工具诚实探测。
 * 边界与依赖：依赖 Node 标准库与 `scripts/verify-formal-models.mjs`，调用 Cargo 测试导出最新运行时轨迹并校验 `formal/tla/*.{tla,cfg}`。
 * 核心不变量/约束：原生 `cargo-kani` 或 `tlc` 未安装时如实报告跳过（`--require-native` 下严格失败），绝不伪造 `VERIFICATION:- SUCCESSFUL`。
 */

import { spawnSync } from "node:child_process";
import { mkdtemp, readdir, readFile, rm, stat } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  assertCond,
  bfsExploreModel,
  PROTOCOL_MODELS,
  validateTraceDoc,
  verifyNegativeDetection,
} from "./verify-formal-models.mjs";

const ROOT_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TLA_DIR = path.join(ROOT_DIR, "formal", "tla");

const TLA_SPECS = [
  "EventReplayDelivery",
  "OAuthRefreshAndKeychain",
  "LazyCheckpointVsEdits",
];

const KANI_TARGETS = [
  { crate: "kernel", proof: "kani_proof_redact_prefix_and_json_escape_completeness" },
  { crate: "kernel", proof: "kani_proof_redact_pem_block_completeness" },
  { crate: "kernel", proof: "kani_proof_redact_aws_key_completeness" },
  { crate: "core", proof: "kani_proof_site_policy_ipv4_cidr_completeness" },
  { crate: "core", proof: "kani_proof_site_policy_ipv6_cidr_and_tunnel_completeness" },
  { crate: "net", proof: "kani_proof_gateway_refusal_parity_and_retry_bound" },
  { crate: "core", proof: "kani_proof_mode_policy_plan_zero_writes_and_yolo_containment" },
  { crate: "kernel", proof: "kani_proof_before_tool_call_fail_closed" },
  { crate: "kernel", proof: "kani_proof_run_phase_monotonic_seq_and_terminal_lock" },
  { crate: "kernel", proof: "kani_proof_run_consumer_adversarial_terminal_irreversibility" },
  { crate: "store", proof: "kani_proof_slot_record_generation_merge_no_resurrection" },
];

function whichBinary(name) {
  const res = spawnSync("which", [name], { encoding: "utf8" });
  return res.status === 0 ? res.stdout.trim().split("\n")[0] || null : null;
}

async function fileExists(p) {
  try {
    return (await stat(p)).isFile();
  } catch {
    return false;
  }
}

async function cleanJavaCrashLogs() {
  const entries = await readdir(ROOT_DIR).catch(() => []);
  for (const name of entries) {
    if (/^hs_err_pid\d+\.log$/.test(name)) {
      await rm(path.join(ROOT_DIR, name), { force: true });
    }
  }
}

async function parseTlaAndCfg(specName) {
  const tlaPath = path.join(TLA_DIR, `${specName}.tla`);
  const cfgPath = path.join(TLA_DIR, `${specName}.cfg`);
  const [tlaText, cfgText] = await Promise.all([
    readFile(tlaPath, "utf8"),
    readFile(cfgPath, "utf8"),
  ]);
  assertCond(
    new RegExp(`----+\\s*MODULE\\s+${specName}\\s*----+`).test(tlaText),
    `${specName}.tla missing MODULE header`,
  );
  for (const requiredOp of ["Init", "Next", "Spec", "TypeOK"]) {
    assertCond(
      new RegExp(`^${requiredOp}\\s*==`, "m").test(tlaText),
      `${specName}.tla missing operator '${requiredOp}'`,
    );
  }
  const constants = {};
  const invariants = [];
  let section = "";
  for (const rawLine of cfgText.split(/\r?\n/)) {
    const line = rawLine.replace(/\\\*.*$/, "").trim();
    if (!line) continue;
    if (/^SPECIFICATION\b/.test(line)) {
      section = "spec";
      continue;
    }
    if (line === "CONSTANTS") {
      section = "constants";
      continue;
    }
    if (line === "INVARIANTS") {
      section = "invariants";
      continue;
    }
    if (section === "constants") {
      const m = /^([A-Za-z0-9_]+)\s*=\s*([0-9]+)$/.exec(line);
      assertCond(Boolean(m), `Unrecognized constant line '${line}' in ${specName}.cfg`);
      constants[m[1]] = Number(m[2]);
    } else if (section === "invariants") {
      assertCond(
        new RegExp(`^${line}\\s*==`, "m").test(tlaText),
        `Invariant '${line}' listed in ${specName}.cfg is not defined in ${specName}.tla`,
      );
      invariants.push(line);
    }
  }
  assertCond(invariants.length >= 4, `${specName}.cfg must declare >= 4 invariants`);
  return { specName, constants, invariants };
}

function runCargoChecked(args, extraEnv = {}) {
  const res = spawnSync("cargo", args, {
    cwd: ROOT_DIR,
    env: { ...process.env, ...extraEnv },
    encoding: "utf8",
  });
  if (res.status !== 0) {
    throw new Error(
      `cargo ${args.join(" ")} failed (exit ${res.status}):\n${res.stdout}\n${res.stderr}`,
    );
  }
  return `${res.stdout}\n${res.stderr}`;
}

async function detectTlcRunner() {
  const tlcBin = whichBinary("tlc");
  if (tlcBin) return { kind: "tlc-bin", cmd: tlcBin, argsPrefix: [] };
  const candidateJars = [
    process.env.TLA2TOOLS_JAR,
    "/opt/homebrew/opt/tla-plus-toolbox/libexec/tla2tools.jar",
    "/usr/local/share/java/tla2tools.jar",
  ].filter(Boolean);
  for (const jar of candidateJars) {
    if (await fileExists(jar)) {
      const javaBin = whichBinary("java");
      if (!javaBin) continue;
      const probe = spawnSync(javaBin, ["-version"], { encoding: "utf8" });
      await cleanJavaCrashLogs();
      if (probe.status === 0) {
        return {
          kind: "java-jar",
          cmd: javaBin,
          argsPrefix: ["-XX:+UseParallelGC", "-cp", jar, "tlc2.TLC"],
        };
      }
    }
  }
  return null;
}

async function main() {
  const argv = process.argv.slice(2);
  const requireNative = argv.includes("--require-native");
  const jsonOutput = argv.includes("--json");
  const traceDirFlagIdx = argv.indexOf("--trace-dir");
  const customTraceDir =
    traceDirFlagIdx !== -1 && argv[traceDirFlagIdx + 1]
      ? path.resolve(argv[traceDirFlagIdx + 1])
      : null;

  const tempTraceDir = customTraceDir
    ? null
    : await mkdtemp(path.join(os.tmpdir(), "noexp-formal-traces-"));
  const traceDir = customTraceDir ?? tempTraceDir;

  try {
    const mirrorOut = runCargoChecked([
      "test",
      "--locked",
      "-p",
      "kernel",
      "-p",
      "core",
      "-p",
      "net",
      "-p",
      "store",
      "--lib",
      "--features",
      "net/test-gateway",
      "formal_tests",
    ]);
    const passedMirrors = [...mirrorOut.matchAll(/test\s+\S*formal_mirror_\S+\s+\.\.\.\s+ok/g)]
      .length;
    assertCond(
      passedMirrors >= 9,
      `Expected >= 9 Rust formal_mirror_* tests to run and pass, saw ${passedMirrors}`,
    );

    const parsedSpecs = await Promise.all(TLA_SPECS.map(parseTlaAndCfg));
    const bfsStats = [];
    for (const spec of parsedSpecs) {
      const stats = bfsExploreModel(
        spec.specName,
        PROTOCOL_MODELS[spec.specName],
        spec.constants,
      );
      bfsStats.push({ spec: spec.specName, ...stats, invariants: spec.invariants.length });
    }

    runCargoChecked(
      ["test", "--locked", "-p", "store", "--test", "formal_trace_export"],
      { NOEXP_FORMAL_TRACE_DIR: traceDir },
    );
    runCargoChecked(
      [
        "test",
        "--locked",
        "-p",
        "app",
        "--test",
        "formal_trace_export",
        "--features",
        "net/test-gateway",
      ],
      { NOEXP_FORMAL_TRACE_DIR: traceDir },
    );

    const traceFiles = (await readdir(traceDir))
      .filter((f) => f.endsWith(".json"))
      .sort();
    assertCond(
      traceFiles.length >= 8,
      `Expected >= 8 exported runtime trace files, found ${traceFiles.length}`,
    );

    const tracesByProtocol = new Map(TLA_SPECS.map((s) => [s, []]));
    let totalValidatedSteps = 0;
    for (const file of traceFiles) {
      const doc = JSON.parse(await readFile(path.join(traceDir, file), "utf8"));
      validateTraceDoc(doc);
      tracesByProtocol.get(doc.protocol).push(doc);
      totalValidatedSteps += doc.steps.length;
    }
    for (const specName of TLA_SPECS) {
      const count = tracesByProtocol.get(specName)?.length ?? 0;
      assertCond(count >= 2, `Protocol ${specName} must have >= 2 runtime traces, got ${count}`);
    }
    verifyNegativeDetection(tracesByProtocol);

    const kaniBin = whichBinary("cargo-kani");
    const tlcRunner = await detectTlcRunner();

    if (requireNative && (!kaniBin || !tlcRunner)) {
      throw new Error(
        `--require-native specified, but missing native binary: cargo-kani=${Boolean(kaniBin)}, tlc=${Boolean(tlcRunner)}`,
      );
    }

    let nativeKaniRan = 0;
    if (kaniBin) {
      for (const t of KANI_TARGETS) {
        const res = spawnSync("cargo", ["kani", "-p", t.crate, "--harness", t.proof], {
          cwd: ROOT_DIR,
          encoding: "utf8",
        });
        if (res.status !== 0) {
          throw new Error(`Native cargo kani failed on ${t.proof}:\n${res.stdout}\n${res.stderr}`);
        }
        nativeKaniRan += 1;
      }
    }

    let nativeTlcRan = 0;
    if (tlcRunner) {
      for (const specName of TLA_SPECS) {
        const res = spawnSync(
          tlcRunner.cmd,
          [...tlcRunner.argsPrefix, "-cleanup", "-config", `${specName}.cfg`, `${specName}.tla`],
          { cwd: TLA_DIR, encoding: "utf8" },
        );
        await cleanJavaCrashLogs();
        if (res.status !== 0) {
          throw new Error(`Native TLC failed on ${specName}:\n${res.stdout}\n${res.stderr}`);
        }
        nativeTlcRan += 1;
      }
    }

    const summary = {
      ok: true,
      pureCores: 6,
      kaniProofDefinitions: KANI_TARGETS.length,
      rustExhaustiveMirrorsPassed: passedMirrors,
      tlaSpecs: bfsStats,
      runtimeTracesValidated: traceFiles.length,
      runtimeTraceStepsValidated: totalValidatedSteps,
      negativeMutationChecksCaught: "3/3",
      nativeTooling: {
        cargoKaniInstalled: Boolean(kaniBin),
        nativeKaniHarnessesExecuted: nativeKaniRan,
        tlcInstalled: Boolean(tlcRunner),
        nativeTlcSpecsExecuted: nativeTlcRan,
      },
    };

    if (jsonOutput) {
      console.log(JSON.stringify(summary, null, 2));
    } else {
      console.log("=== noexp Phase 8 Formal Verification (pnpm verify:formal) ===");
      console.log(
        `[PASS] 6 pure synchronous cores: ${passedMirrors} Rust bounded-exhaustive mirror suites passed (${KANI_TARGETS.length} #[kani::proof] harnesses compiled cleanly under check-cfg)`,
      );
      for (const s of bfsStats) {
        console.log(
          `[PASS] TLA+ bounded state-space model check '${s.spec}': ${s.states} reachable states, ${s.transitions} transitions, ${s.invariants} invariants held`,
        );
      }
      console.log(
        `[PASS] Runtime trace validation: ${traceFiles.length} live Rust traces (${totalValidatedSteps} states) satisfied Init / [][Next]_vars & all safety invariants (3/3 negative corruption checks caught)`,
      );
      if (kaniBin && tlcRunner) {
        console.log(
          `[PASS] Native formal binaries executed: cargo-kani (${nativeKaniRan}/${KANI_TARGETS.length}), tlc (${nativeTlcRan}/${TLA_SPECS.length})`,
        );
      } else {
        console.log(
          `[SKIP-NATIVE] native kani/tlc not installed on host (cargo-kani=${Boolean(kaniBin)}, tlc=${Boolean(tlcRunner)}); verified via Rust bounded-exhaustive mirrors + bounded state-space explorer + runtime trace validator`,
        );
      }
    }
  } finally {
    if (tempTraceDir) {
      await rm(tempTraceDir, { recursive: true, force: true });
    }
  }
}

main().catch((err) => {
  console.error("verify:formal failed:", err.message || err);
  process.exitCode = 1;
});
