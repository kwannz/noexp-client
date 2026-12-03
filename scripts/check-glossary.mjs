/**
 * 职责：静态检查 #9（M12 #2 / docs/glossary.md），确保代码与事件名中不再出现已废弃的术语标识符。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs`，被 `scripts/check.mjs` 调用。
 * 核心不变量/约束：跳过 `crates/store/src/migrations/` 与注释行，其余 `.rs`/`.ts`/`.tsx` 源码全部扫描。
 */

import { createRepoSnapshot } from "./check-snapshot.mjs";

const SCANNED_EXTS = new Set([".rs", ".ts", ".tsx"]);

/**
 * Deprecated code-level glossary identifiers & event channel prefixes (M12 #2 / docs/glossary.md).
 * SQLite table/column names remain unchanged inside `crates/store/src/migrations/` and SQL strings.
 */
const DEPRECATED_CODE_TERMS = [
  { term: "ScenarioPreset", replacement: "Skill", re: /\bScenarioPreset\b/ },
  { term: "OffloadedRef", replacement: "StoredOutput", re: /\bOffloadedRef\b/ },
  { term: "ApprovalRequest", replacement: "AskRequest", re: /\bApprovalRequest\b/ },
  { term: "ApprovalDecision", replacement: "AskDecision", re: /\bApprovalDecision\b/ },
  {
    term: "HitlApprovalResolvedPayload",
    replacement: "AskResolvedPayload",
    re: /\bHitlApprovalResolvedPayload\b/,
  },
  { term: "ApprovalGate", replacement: "AskGate", re: /\bApprovalGate\b/ },
  { term: "HarnessEvent", replacement: "RunEvent", re: /\bHarnessEvent\b/ },
  { term: "HarnessPhase", replacement: "RunPhase", re: /\bHarnessPhase\b/ },
  { term: "HarnessPhasePayload", replacement: "RunPhasePayload", re: /\bHarnessPhasePayload\b/ },
  { term: "HarnessDeltaPayload", replacement: "RunDeltaPayload", re: /\bHarnessDeltaPayload\b/ },
  {
    term: "HarnessAttemptResetPayload",
    replacement: "RunAttemptResetPayload",
    re: /\bHarnessAttemptResetPayload\b/,
  },
  { term: "HarnessDonePayload", replacement: "RunDonePayload", re: /\bHarnessDonePayload\b/ },
  { term: "HarnessErrorPayload", replacement: "RunErrorPayload", re: /\bHarnessErrorPayload\b/ },
  { term: "HarnessRunner", replacement: "RunEngine", re: /\bHarnessRunner\b/ },
  { term: "HitlApprovalBanner", replacement: "AskBanner", re: /\bHitlApprovalBanner\b/ },
  { term: "useHarnessEvents", replacement: "useRunEvents", re: /\buseHarnessEvents\b/ },
  {
    term: "harness:* event",
    replacement: "run:*",
    re: /["']harness:(?:phase|reasoning|delta|attempt_reset|done|error)["']/,
  },
  {
    term: "hitl:* event",
    replacement: "ask:*",
    re: /["']hitl:approval_(?:required|resolved)["']/,
  },
];

// Fast combined pre-filter regex so lines without any deprecated token skip all 18 checks in 1 match.
const QUICK_PREFILTER =
  /\b(?:ScenarioPreset|OffloadedRef|ApprovalRequest|ApprovalDecision|HitlApprovalResolvedPayload|ApprovalGate|Harness(?:Event|Phase|PhasePayload|DeltaPayload|AttemptResetPayload|DonePayload|ErrorPayload|Runner)|HitlApprovalBanner|useHarnessEvents)\b|["'](?:harness:|hitl:approval_)/;

/**
 * 9. Glossary code terminology alignment check (M12 #2 / docs/glossary.md) [ENFORCED].
 */
export async function checkGlossaryCodeTerms(rootDir, snapshot) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];

  for (const prefix of ["crates/", "src/"]) {
    for (const relPath of snap.filesUnder(prefix, SCANNED_EXTS)) {
      if (relPath.startsWith("crates/store/src/migrations/")) continue;

      const text = snap.readText(relPath) ?? "";
      if (!QUICK_PREFILTER.test(text)) continue;
      const lines = text.split("\n");

      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (
          !trimmed ||
          trimmed.startsWith("//") ||
          trimmed.startsWith("/*") ||
          trimmed.startsWith("*")
        ) {
          continue;
        }
        const codePart = line.replace(/\/\/.*$/, "");
        if (!QUICK_PREFILTER.test(codePart)) continue;
        for (const { term, replacement, re } of DEPRECATED_CODE_TERMS) {
          if (re.test(codePart)) {
            findings.push({
              rule: "glossary-terms",
              file: relPath,
              line: i + 1,
              message: `deprecated glossary term '${term}' found in code; use '${replacement}' (docs/glossary.md / M12 #2)`,
            });
          }
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}
