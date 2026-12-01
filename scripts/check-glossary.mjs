import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

const SKIP_DIRS = new Set([
  "node_modules",
  "dist",
  "target",
  ".git",
  ".test-cache",
  ".claude",
  ".worktrees",
  "gen",
]);

async function pathExists(p) {
  try {
    await stat(p);
    return true;
  } catch {
    return false;
  }
}

async function walkFiles(dir, results = []) {
  if (!(await pathExists(dir))) return results;
  const entries = await readdir(dir, { withFileTypes: true });
  for (const entry of entries) {
    if (SKIP_DIRS.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      await walkFiles(full, results);
    } else if (entry.isFile()) {
      results.push(full);
    }
  }
  return results;
}

function rel(rootDir, filePath) {
  return path.relative(rootDir, filePath).split(path.sep).join("/");
}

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

/**
 * 9. Glossary code terminology alignment check (M12 #2 / docs/glossary.md) [ENFORCED].
 */
export async function checkGlossaryCodeTerms(rootDir) {
  const findings = [];
  const roots = ["crates", "src"];

  for (const sub of roots) {
    const files = await walkFiles(path.join(rootDir, sub));
    for (const file of files) {
      const ext = path.extname(file);
      if (![".rs", ".ts", ".tsx"].includes(ext)) continue;
      const relPath = rel(rootDir, file);
      if (relPath.startsWith("crates/store/src/migrations/")) continue;

      const text = await readFile(file, "utf8");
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
        // Strip inline `//` comments so doc notes explaining legacy aliases do not false-positive.
        const codePart = line.replace(/\/\/.*$/, "");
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
