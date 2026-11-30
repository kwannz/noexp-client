import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const BINDINGS_DIR = path.join(ROOT, "src", "core", "bindings");

const REQUIRED_BINDINGS = [
  "AppErrorPayload",
  "ApprovalDecision",
  "ApprovalRequest",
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
  "HarnessAttemptResetPayload",
  "HarnessDeltaPayload",
  "HarnessDonePayload",
  "HarnessErrorPayload",
  "HarnessEvent",
  "HarnessPhase",
  "HarnessPhasePayload",
  "HitlApprovalResolvedPayload",
  "MemoryBackendKind",
  "MemoryEntry",
  "MemoryRememberedPayload",
  "MemorySearchHit",
  "MemorySource",
  "MessageNode",
  "MessageRole",
  "ModelCalibration",
  "ModelSpec",
  "OffloadedRef",
  "PalaceConfig",
  "PromptEnhanceResult",
  "RetryMessageRequest",
  "RiskCategory",
  "RuleLayer",
  "RunStartedResponse",
  "RunTraceEvent",
  "ScenarioPreset",
  "SendMessageRequest",
  "SitePermission",
  "SshConfigAlias",
  "SshExecRequest",
  "SshExecResult",
  "SshHostConfig",
  "SshHostState",
  "SshHostSummary",
  "TokenBudget",
  "TokenUsage",
];

test("A-04: src/core/bindings exports all kernel DTOs, events, and Command without bigint", () => {
  assert.ok(fs.existsSync(BINDINGS_DIR), "src/core/bindings directory must exist");

  const indexPath = path.join(BINDINGS_DIR, "index.ts");
  assert.ok(fs.existsSync(indexPath), "src/core/bindings/index.ts must exist");
  const indexContent = fs.readFileSync(indexPath, "utf8");

  for (const typeName of REQUIRED_BINDINGS) {
    const filePath = path.join(BINDINGS_DIR, `${typeName}.ts`);
    assert.ok(fs.existsSync(filePath), `Missing generated binding: ${typeName}.ts`);
    const content = fs.readFileSync(filePath, "utf8");
    assert.ok(
      !/\bbigint\b/.test(content),
      `${typeName}.ts must not contain bigint (u64/usize fields must map to number)`,
    );
    assert.ok(
      indexContent.includes(`export type { ${typeName} } from "./${typeName}";`),
      `index.ts must re-export ${typeName}`,
    );
  }
});

test("A-04: generated BrowserAction, RiskCategory, and RunStartedResponse preserve exact serde wire shapes", () => {
  const browserAction = fs.readFileSync(
    path.join(BINDINGS_DIR, "BrowserAction.ts"),
    "utf8",
  );
  for (const variant of ["navigate", "wait", "fill", "click", "snapshot"]) {
    assert.ok(
      browserAction.includes(`"type": "${variant}"`),
      `BrowserAction.ts missing variant ${variant}`,
    );
  }
  assert.ok(
    !browserAction.includes("eval_js"),
    "BrowserAction.ts must not expose removed eval_js variant",
  );

  const riskCategory = fs.readFileSync(
    path.join(BINDINGS_DIR, "RiskCategory.ts"),
    "utf8",
  );
  assert.ok(riskCategory.includes(`"captcha_or_2fa"`));
  assert.ok(riskCategory.includes(`"high_risk_ssh"`));

  const runStarted = fs.readFileSync(
    path.join(BINDINGS_DIR, "RunStartedResponse.ts"),
    "utf8",
  );
  assert.ok(
    runStarted.includes("userMessageId?: string | null"),
    "RunStartedResponse.userMessageId must be optional nullable",
  );

  const artifactsTs = fs.readFileSync(
    path.join(ROOT, "src", "core", "artifacts.ts"),
    "utf8",
  );
  assert.ok(
    artifactsTs.includes("export interface ArtifactPreview"),
    "Frontend-only ArtifactPreview must live in src/core/artifacts.ts",
  );
});

test("A-04: handwritten src/types/ipc.ts is deleted and no frontend file imports @/types/ipc", () => {
  assert.equal(
    fs.existsSync(path.join(ROOT, "src", "types", "ipc.ts")),
    false,
    "handwritten src/types/ipc.ts must be deleted",
  );

  const stack = [path.join(ROOT, "src")];
  while (stack.length > 0) {
    const dir = stack.pop();
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (/\.(ts|tsx)$/.test(entry.name)) {
        const src = fs.readFileSync(full, "utf8");
        assert.doesNotMatch(
          src,
          /@\/types\/ipc/,
          `${path.relative(ROOT, full)} must import generated types from @/core/bindings instead of @/types/ipc`,
        );
      }
    }
  }
});
