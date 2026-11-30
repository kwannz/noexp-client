import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const ROOT = process.cwd();

test("S-01: preview panel never opens model HTML in a same-origin tab and keeps iframe sandbox isolated", () => {
  const splitWorkspacePath = path.join(ROOT, "src/components/SplitWorkspace.tsx");
  const source = fs.readFileSync(splitWorkspacePath, "utf8");

  assert.doesNotMatch(
    source,
    /\bwindow\.open\s*\(/,
    "SplitWorkspace must not open blob/artifact HTML via window.open (same-origin escape)",
  );
  assert.doesNotMatch(
    source,
    /\bhandleOpenInNewTab\b/,
    "handleOpenInNewTab handler must be removed",
  );
  assert.doesNotMatch(
    source,
    /Open in new tab/i,
    "Open in new tab button/tooltip must be removed from preview toolbar",
  );

  const sandboxMatch = source.match(/<iframe[\s\S]*?sandbox="([^"]+)"/);
  assert.ok(sandboxMatch, "Preview iframe must declare an explicit sandbox attribute");
  const sandboxTokens = sandboxMatch[1].split(/\s+/).filter(Boolean);
  assert.ok(
    !sandboxTokens.includes("allow-same-origin"),
    "Preview iframe sandbox must never include allow-same-origin",
  );
  assert.ok(
    !sandboxTokens.includes("allow-top-navigation"),
    "Preview iframe sandbox must never include allow-top-navigation",
  );
  assert.ok(
    !sandboxTokens.includes("allow-popups"),
    "Preview iframe sandbox must never include allow-popups",
  );
});
