/**
 * 职责：静态检查 #14（MOTION-01），禁止 `src/` 中使用 `transition-all` 及在 `src/ui/` 外内联复制 `PRESS_TRANSITION`。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs`，被 `scripts/check.mjs` 调用。
 * 核心不变量/约束：扫描 `src/` 下全部 `.ts`/`.tsx`/`.css` 文件，跳过注释行，保持零放宽。
 */

import { createRepoSnapshot } from "./check-snapshot.mjs";

const SCANNED_EXTENSIONS = new Set([".ts", ".tsx", ".css"]);
const TRANSITION_ALL_RE = /(?<![\w-])transition-all(?![\w-])|\btransition(?:-property)?\s*:\s*all\b/;
const PRESS_TRANSITION_LITERAL = "transition-[background-color,border-color,color,opacity,transform]";

export async function checkMotionTransitions(rootDir, snapshot) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];
  for (const relPath of snap.filesUnder("src/", SCANNED_EXTENSIONS)) {
    const text = snap.readText(relPath) ?? "";
    if (!text.includes("transition")) continue;
    const lines = text.split("\n");
    for (let i = 0; i < lines.length; i += 1) {
      const trimmed = lines[i].trim();
      if (trimmed.startsWith("//") || trimmed.startsWith("*") || trimmed.startsWith("/*")) continue;
      if (TRANSITION_ALL_RE.test(lines[i])) {
        findings.push({
          rule: "motion-transitions",
          file: relPath,
          line: i + 1,
          message: "transition-all animates layout properties; list only the properties that change (transform, opacity, colors)",
        });
      }
      if (!relPath.startsWith("src/ui/") && lines[i].includes(PRESS_TRANSITION_LITERAL)) {
        findings.push({
          rule: "motion-transitions",
          file: relPath,
          line: i + 1,
          message: "inlined press transition; use PRESS_TRANSITION from @/ui/motion",
        });
      }
    }
  }
  return { status: "active", severity: "error", findings };
}
