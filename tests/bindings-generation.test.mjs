import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import ts from "typescript";
import { checkHandwrittenIpcTypes } from "../scripts/check.mjs";

const ROOT = path.resolve(import.meta.dirname, "..");
const BINDINGS_DIR = path.join(ROOT, "src", "core", "bindings");

const REQUIRED_BINDINGS = [
  "AppErrorPayload",
  "AskDecision",
  "AskRequest",
  "AskKind",
  "Attachment",
  "BrowserAction",
  "BrowserControlState",
  "BrowserExecRequest",
  "BrowserExecResult",
  "BrowserHandOffInfo",
  "BrowserProfileInfo",
  "BrowserSpaceState",
  "BrowserSpaceStatus",
  "CapabilityKind",
  "ClientLogEntry",
  "Command",
  "CompactionLevel",
  "CompactionSegment",
  "Conversation",
  "ConversationCapability",
  "ConversationPalaceMount",
  "ConversationTreeView",
  "ErrorClass",
  "GlobalConfig",
  "RunAttemptResetPayload",
  "RunDeltaPayload",
  "RunDonePayload",
  "RunErrorPayload",
  "RunEvent",
  "RunPhase",
  "RunPhasePayload",
  "AskResolvedPayload",
  "MemoryBackendKind",
  "MemoryEntry",
  "MemoryRememberedPayload",
  "MemorySearchHit",
  "MemorySource",
  "MessageNode",
  "MessageRole",
  "ModelSpec",
  "StoredOutput",
  "PalaceConfig",
  "PromptEnhanceResult",
  "RetryMessageRequest",
  "RiskCategory",
  "RuleLayer",
  "RunStartedResponse",
  "RunTraceEvent",
  "Skill",
  "SendMessageRequest",
  "SitePermission",
  "SshConfigAlias",
  "SshExecRequest",
  "SshExecResult",
  "SshHostConfig",
  "SshHostState",
  "SshHostSummary",
  "SshPortForward",
  "TokenBudget",
  "TokenUsage",
  "UserRuleAction",
];

function containsBigInt(checker, type, visited = new Set()) {
  if (!type || visited.has(type)) return false;
  visited.add(type);
  if ((type.flags & (ts.TypeFlags.BigIntLike | ts.TypeFlags.BigInt)) !== 0) {
    return true;
  }
  if (type.isUnionOrIntersection()) {
    return type.types.some((t) => containsBigInt(checker, t, visited));
  }
  if (checker.isArrayType(type) || checker.isTupleType(type)) {
    const args = checker.getTypeArguments(type);
    if (args.some((t) => containsBigInt(checker, t, visited))) return true;
  }
  for (const prop of type.getProperties()) {
    const decl = prop.valueDeclaration ?? prop.declarations?.[0];
    if (!decl) continue;
    const propType = checker.getTypeOfSymbolAtLocation(prop, decl);
    if (containsBigInt(checker, propType, visited)) return true;
  }
  return false;
}

test("A-04: src/core/bindings exports all kernel DTOs, events, and Command without bigint (verified via TypeScript compiler)", () => {
  assert.ok(fs.existsSync(BINDINGS_DIR), "src/core/bindings directory must exist");
  const indexPath = path.join(BINDINGS_DIR, "index.ts");
  assert.ok(fs.existsSync(indexPath), "src/core/bindings/index.ts must exist");

  const program = ts.createProgram([indexPath], {
    strict: true,
    noEmit: true,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
  });
  const checker = program.getTypeChecker();
  const sourceFile = program.getSourceFile(indexPath);
  assert.ok(sourceFile, "TypeScript program must load src/core/bindings/index.ts");

  const moduleSymbol = checker.getSymbolAtLocation(sourceFile);
  assert.ok(moduleSymbol, "bindings/index.ts must expose a module symbol");
  const exportedSymbols = new Map(
    checker.getExportsOfModule(moduleSymbol).map((sym) => [sym.getName(), sym]),
  );

  for (const typeName of REQUIRED_BINDINGS) {
    assert.ok(
      exportedSymbols.has(typeName),
      `src/core/bindings/index.ts must export type ${typeName}`,
    );
  }

  for (const [typeName, sym] of exportedSymbols) {
    const declaredType = checker.getDeclaredTypeOfSymbol(sym);
    assert.equal(
      containsBigInt(checker, declaredType),
      false,
      `${typeName} must not contain bigint (u64/usize fields must map to number)`,
    );
  }
});

test("A-04: generated BrowserAction, RiskCategory, RunStartedResponse, UserRuleAction, and ArtifactPreview type-check exact serde wire shapes", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bindings-typecheck-"));
  const harnessPath = path.join(tmpDir, "wire-shape-check.ts");
  const bindingsImport = path.join(BINDINGS_DIR, "index.ts").split(path.sep).join("/");
  const artifactsImport = path
    .join(ROOT, "src", "core", "artifacts.ts")
    .split(path.sep)
    .join("/");

  try {
    fs.writeFileSync(
      harnessPath,
      [
        `import type { BrowserAction, RiskCategory, RunStartedResponse, UserRuleAction } from "${bindingsImport}";`,
        `import type { ArtifactPreview } from "${artifactsImport}";`,
        `export const actions: BrowserAction[] = [`,
        `  { type: "navigate", url: "https://example.com" },`,
        `  { type: "wait", ms: 100 },`,
        `  { type: "fill", selector: "#q", value: "hi" },`,
        `  { type: "click", selector: "#go" },`,
        `  { type: "snapshot", max_chars: 1000 },`,
        `];`,
        `// @ts-expect-error removed eval_js variant must not exist`,
        `export const invalidAction: BrowserAction = { type: "eval_js", code: "1+1" };`,
        `export const risks: RiskCategory[] = ["captcha_or_2fa", "high_risk_ssh"];`,
        `export const runStartedNullable: RunStartedResponse = { runId: "r1", assistantMessageId: "a1", userMessageId: null };`,
        `export const runStartedOmitted: RunStartedResponse = { runId: "r2", assistantMessageId: "a2" };`,
        `export const ruleActions: UserRuleAction[] = ["ask", "deny"];`,
        `// @ts-expect-error UserRuleAction must not allow "allow"`,
        `export const invalidRuleAction: UserRuleAction = "allow";`,
        `export const preview: ArtifactPreview = { id: "p1", title: "Demo", language: "html", code: "<h1>Hi</h1>" };`,
      ].join("\n"),
    );

    const program = ts.createProgram([harnessPath], {
      strict: true,
      noEmit: true,
      skipLibCheck: true,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    });
    const diagnostics = ts
      .getPreEmitDiagnostics(program, program.getSourceFile(harnessPath))
      .map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n"));
    assert.deepEqual(
      diagnostics,
      [],
      `Generated bindings wire shape type-check failed:\n${diagnostics.join("\n")}`,
    );
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("A-04: handwritten src/types/ipc.ts is deleted and static gate passes", async () => {
  assert.equal(
    fs.existsSync(path.join(ROOT, "src", "types", "ipc.ts")),
    false,
    "handwritten src/types/ipc.ts must be deleted",
  );
  const check = await checkHandwrittenIpcTypes(ROOT);
  assert.deepEqual(check.findings, []);
});
