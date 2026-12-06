/**
 * 职责：静态检查 #22（AGENTS.md 密钥与凭据零入库），拦截源码、配置与文档中硬编码的 API Key、云令牌与私钥 PEM。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs` 与 `scripts/check-exports.mjs`（`isRustTestFile`），被 `scripts/check.mjs` 调用。
 * 核心不变量/约束：`sk-` 前缀必须带负向后行断言避免误报 `ask-*`；`sk-` 仅扫描生产代码、配置与文档（跳过 `tests/` 与 `#[cfg(test)]`），而 PEM/GitHub/AWS 令牌仅豁免显式测试占位词。
 */

import { createRepoSnapshot } from "./check-snapshot.mjs";
import { isRustTestFile } from "./check-exports.mjs";

const RULE = "hardcoded-secrets";

// Explicit placeholder markers for synthetic redaction/security test fixtures.
const PLACEHOLDER_MARKER_RE = /(?:^|[^A-Za-z])(?:FAKE|EXAMPLE|DUMMY|REDACTED|PLACEHOLDER|YOUR_API_KEY|TEST_ONLY)(?:[^A-Za-z]|$)|FAKE[A-Za-z0-9]/i;

// High-confidence patterns checked across all tracked/scanned files (including tests, unless marked FAKE/EXAMPLE/DUMMY/REDACTED).
const UNIVERSAL_SECRET_PATTERNS = [
  {
    label: "GitHub token",
    re: /(?<![A-Za-z0-9_])gh[pousr]_[A-Za-z0-9]{20,}/,
  },
  {
    label: "AWS access key",
    re: /(?<![A-Za-z0-9_])AKIA[0-9A-Z]{16}(?![A-Za-z0-9_])/,
  },
  {
    label: "PEM private key",
    re: /-----BEGIN (?:RSA |OPENSSH |EC |DSA |ENCRYPTED )?PRIVATE KEY-----/,
  },
];

// `sk-` API key pattern with negative lookbehind so identifiers like `ask-allow-session-prefix` never match.
const SK_SECRET_RE = /(?<![A-Za-z0-9_-])sk-(?:proj-)?[A-Za-z0-9_-]{20,}/;

function isTestOnlyPath(relPath) {
  return (
    relPath.startsWith("tests/") ||
    relPath.startsWith("bench/") ||
    relPath.startsWith("src-tauri/tests/") ||
    (relPath.endsWith(".rs") && isRustTestFile(relPath))
  );
}

/**
 * 22. Hardcoded secrets & private keys check (AGENTS.md: 密钥与凭据零入库) [ENFORCED].
 */
export async function checkHardcodedSecrets(rootDir, stripRustTestModules, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];

  for (const relPath of snap.allFiles) {
    // Skip lockfiles if ever added, and skip this check script's own pattern definitions.
    if (relPath === "Cargo.lock" || relPath === "pnpm-lock.yaml") continue;
    const raw = snap.readText(relPath) ?? "";
    const testPath = isTestOnlyPath(relPath);

    // Quick pre-check before splitting lines.
    const mayHaveUniversal =
      raw.includes("ghp_") ||
      raw.includes("gho_") ||
      raw.includes("ghu_") ||
      raw.includes("ghs_") ||
      raw.includes("ghr_") ||
      raw.includes("AKIA") ||
      raw.includes("PRIVATE KEY-----");
    const mayHaveSk = !testPath && raw.includes("sk-");
    if (!mayHaveUniversal && !mayHaveSk) continue;

    const rawLines = raw.split("\n");
    const prodRustLines =
      mayHaveSk && relPath.endsWith(".rs") && stripRustTestModules
        ? snap.rustStrippedLines(relPath, stripRustTestModules)
        : null;

    for (let i = 0; i < rawLines.length; i += 1) {
      const line = rawLines[i];
      if (!line) continue;
      // For PEM headers in test fixtures, a FAKE marker may sit on the same or following line.
      const contextWindow = `${line}\n${rawLines[i + 1] ?? ""}`;
      const isMarkedPlaceholder = PLACEHOLDER_MARKER_RE.test(contextWindow);

      if (mayHaveUniversal) {
        for (const { label, re } of UNIVERSAL_SECRET_PATTERNS) {
          if (re.test(line) && !isMarkedPlaceholder) {
            findings.push({
              rule: RULE,
              file: relPath,
              line: i + 1,
              message: `hardcoded ${label} detected; never commit real credentials or private keys (AGENTS.md)`,
            });
          }
        }
      }

      if (mayHaveSk) {
        const scanLine = prodRustLines ? prodRustLines[i] : line;
        if (scanLine && SK_SECRET_RE.test(scanLine) && !PLACEHOLDER_MARKER_RE.test(scanLine)) {
          findings.push({
            rule: RULE,
            file: relPath,
            line: i + 1,
            message: `hardcoded API key ('sk-...') detected in production code, config, or docs; load credentials at runtime only (AGENTS.md)`,
          });
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}
