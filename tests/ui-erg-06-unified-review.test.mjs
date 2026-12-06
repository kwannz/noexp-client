import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import postcss from "postcss";
import tailwindcss from "tailwindcss";
import { bundleBrowserIife, bundleHarness } from "./helpers/ssr.mjs";
import { chromiumExecutable, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

const CACHE_DIR = path.resolve(".test-cache/ui-erg-06");

test.after(async () => {
  await rm(CACHE_DIR, { recursive: true, force: true });
});

test("[UI-ERG-06] subtle and hairline RGB alpha tokens work with Tailwind /opacity modifiers across all presets and tool tabs use primary accent", async () => {
  const source = await readFile(path.resolve("src/index.css"), "utf8");
  const result = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(source, {
    from: path.resolve("src/index.css"),
  });
  const css = result.css;

  // Every preset block (warm, paper, codex, orchid x light/dark) must declare RGB + alpha channels for subtle and hairline.
  for (const token of [
    "--bg-subtle-rgb",
    "--bg-subtle-alpha",
    "--border-hairline-rgb",
    "--border-hairline-alpha",
  ]) {
    const matches = source.match(new RegExp(`${token}\\s*:`, "g")) ?? [];
    assert.equal(matches.length, 8, `${token} must be declared in all 8 light/dark preset blocks (found ${matches.length})`);
  }

  // Tailwind /opacity utilities must compile with <alpha-value> multiplied into the channel alpha.
  assert.match(
    css,
    /\.bg-subtle\\\/40\s*\{[^}]*rgb\(var\(--bg-subtle-rgb\)\s*\/\s*calc\(var\(--bg-subtle-alpha\)\s*\*\s*0\.4\)\)/,
    "bg-subtle/40 must resolve via --bg-subtle-rgb and --bg-subtle-alpha",
  );
  assert.match(
    css,
    /\.border-hairline\\\/70\s*\{[^}]*rgb\(var\(--border-hairline-rgb\)\s*\/\s*calc\(var\(--border-hairline-alpha\)\s*\*\s*0\.7\)\)/,
    "border-hairline/70 must resolve via --border-hairline-rgb and --border-hairline-alpha",
  );

  // Active right-pane tab underline uses primary/warm accent instead of isolated emerald.
  const activeTabRule = source.match(/\.workspace-tool-tabs\s*>\s*button\[aria-pressed="true"\]\s*\{[^}]*\}/)?.[0] ?? "";
  assert.ok(activeTabRule, "active workspace tool tab rule must exist");
  assert.doesNotMatch(activeTabRule, /--accent-emerald/, "active workspace tool tab underline must not use lone --accent-emerald");
  assert.match(activeTabRule, /var\(--primary-rgb\)|var\(--accent-warm/, "active workspace tool tab underline must use primary/warm accent");
});

test("[UI-ERG-06] src/core/diff.ts parses C-quoted paths, 512 KiB truncation, untracked files, structured diffs, and preserves stat conservation over randomized inputs", async () => {
  await mkdir(CACHE_DIR, { recursive: true });
  const mod = await bundleHarness(CACHE_DIR, "diff-core", [
    'export { parseWorkspaceDiff, fromStructuredDiff, diffLineNumber } from "@/core/diff";',
  ]);

  // Empty & whitespace
  assert.deepEqual(mod.parseWorkspaceDiff(""), {
    files: [],
    stats: { filesChanged: 0, additions: 0, deletions: 0 },
    truncated: false,
  });
  assert.deepEqual(mod.parseWorkspaceDiff("   \n\t\n"), {
    files: [],
    stats: { filesChanged: 0, additions: 0, deletions: 0 },
    truncated: false,
  });

  // C-quoted UTF-8 path + lines starting with --- / +++ inside hunk + Git blob revision + 512 KiB truncation + untracked file
  const patch = [
    'diff --git "a/\\345\\256\\241\\351\\230\\205 notes.txt" "b/\\345\\256\\241\\351\\230\\205 notes.txt"',
    "index 1111111111111111111111111111111111111111..2222222222222222222222222222222222222222 100644",
    '--- "a/\\345\\256\\241\\351\\230\\205 notes.txt"',
    '+++ "b/\\345\\256\\241\\351\\230\\205 notes.txt"',
    "@@ -1,3 +1,4 @@",
    " keep",
    "--- old text",
    "+++ new text",
    "+cut off line",
    "...[diff truncated at 512 KiB]",
    "# Untracked files:",
    "?? new-untracked.ts",
  ].join("\r\n");

  const parsed = mod.parseWorkspaceDiff(patch);
  assert.equal(parsed.truncated, true);
  assert.equal(parsed.files.length, 2);
  assert.equal(parsed.files[0].path, "审阅 notes.txt");
  assert.equal(parsed.files[0].status, "modified");
  assert.equal(parsed.files[0].truncated, true);
  const lines = parsed.files[0].hunks[0].lines;
  assert.equal(lines[0].kind, "context");
  assert.equal(lines[0].text, "keep");
  assert.equal(lines[0].anchor, undefined);
  assert.deepEqual(lines[1].anchor, {
    path: "审阅 notes.txt",
    line: 2,
    revision: "1111111111111111111111111111111111111111",
  });
  assert.equal(lines[1].text, "-- old text");
  assert.deepEqual(lines[2].anchor, {
    path: "审阅 notes.txt",
    line: 2,
    revision: "2222222222222222222222222222222222222222",
  });
  assert.equal(lines[2].text, "++ new text");
  assert.equal(lines[3].text, "cut off line");
  assert.equal(lines[3].anchor, undefined, "line directly before 512 KiB truncation marker must carry no anchor");
  assert.equal(parsed.files[1].path, "new-untracked.ts");
  assert.equal(parsed.files[1].status, "untracked");

  // fromStructuredDiff adapter
  const structured = mod.fromStructuredDiff({
    scope: "this_turn",
    isGitRepo: true,
    files: [
      {
        path: "src/foo.ts",
        status: "added",
        additions: 1,
        deletions: 0,
        hunks: [{ header: "@@ -0,0 +1,1 @@", lines: [{ kind: "add", oldLine: null, newLine: 1, text: "export const a = 1;" }] }],
      },
      {
        path: "src/weird.ts",
        status: "mystery",
        additions: 0,
        deletions: 0,
        hunks: [],
      },
    ],
  });
  assert.equal(structured.length, 2);
  assert.equal(structured[0].status, "added");
  assert.equal(structured[0].hunks[0].lines[0].kind, "add");
  assert.equal(structured[1].status, "changed");

  // Seeded pseudo-random conservation check (50 random diffs)
  let seed = 0x5eed1234;
  const nextInt = (max) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed % max;
  };
  for (let sample = 0; sample < 50; sample++) {
    const fileCount = 1 + nextInt(4);
    const chunks = [];
    let expectedAdd = 0;
    let expectedDel = 0;
    for (let f = 0; f < fileCount; f++) {
      const name = `dir${f}/file_${sample}_${f}.ts`;
      const adds = nextInt(5);
      const dels = nextInt(5);
      const ctx = 1 + nextInt(3);
      expectedAdd += adds;
      expectedDel += dels;
      chunks.push(`diff --git a/${name} b/${name}`);
      chunks.push(`index ${"a".repeat(40)}..${"b".repeat(40)} 100644`);
      chunks.push(`--- a/${name}`);
      chunks.push(`+++ b/${name}`);
      chunks.push(`@@ -1,${ctx + dels} +1,${ctx + adds} @@`);
      for (let i = 0; i < ctx; i++) chunks.push(` ctx ${i}`);
      for (let i = 0; i < dels; i++) chunks.push(`-del ${i}`);
      for (let i = 0; i < adds; i++) chunks.push(`+add ${i}`);
    }
    const out = mod.parseWorkspaceDiff(chunks.join("\n"));
    assert.equal(out.stats.filesChanged, fileCount);
    assert.equal(out.stats.additions, expectedAdd);
    assert.equal(out.stats.deletions, expectedDel);
    assert.equal(out.files.reduce((s, f) => s + f.additions, 0), out.stats.additions);
    assert.equal(out.files.reduce((s, f) => s + f.deletions, 0), out.stats.deletions);
  }
});

test("[UI-ERG-06] DiffView, ReviewPane, CommitFooter, FanoutComparisonBar, and SplitWorkspace meet unified review requirements", async () => {
  await mkdir(CACHE_DIR, { recursive: true });
  const ui = await bundleHarness(CACHE_DIR, "review-ui", [
    'export { I18nProvider, createTranslator } from "@/core/i18n";',
    'export { DiffView } from "@/ui/DiffView";',
    'export { ReviewPane } from "@/features/review/ReviewPane";',
    'export { useReviewStore, reviewAnnotationKey } from "@/features/review/store";',
    'export { FanoutComparisonBar } from "@/features/fanout/FanoutComparisonBar";',
    'export { useFanoutStore } from "@/features/fanout/store";',
    'export { SplitWorkspace } from "@/app/SplitWorkspace";',
    'export { toolAreaTabs } from "@/app/toolRegistry";',
    'export { useWorkspaceStore } from "@/features/workspace/store";',
  ], { liveZustand: true });

  const h = React.createElement;
  const render = (locale, el) => renderToStaticMarkup(h(ui.I18nProvider, { initialLocale: locale }, el));
  const en = ui.createTranslator("en");
  const zh = ui.createTranslator("zh-CN");

  // 1. toolAreaTabs removes "diff"
  assert.deepEqual(
    ui.toolAreaTabs(false).map((t) => t.id),
    ["files", "preview", "browser", "terminal", "review"],
  );

  // 2. ReviewPane: 3 scopes, branch/worktree badge, Open in Files, anchored annotations, collapsed CommitFooter when 0 files, hooksSlot
  const samplePatch = [
    "diff --git a/src/demo.ts b/src/demo.ts",
    "index 1111111111111111111111111111111111111111..2222222222222222222222222222222222222222 100644",
    "--- a/src/demo.ts",
    "+++ b/src/demo.ts",
    "@@ -1,3 +1,3 @@",
    " const alpha = 1;",
    "-const beta = 2;",
    "+const beta = 3;",
    " const gamma = 4;",
  ].join("\n");

  const key = ui.reviewAnnotationKey("conv-1", "/repo");
  ui.useReviewStore.setState({
    owner: "conv-1",
    scope: "working_tree",
    workingTreeDiffText: samplePatch,
    diff: { scope: "working_tree", isGitRepo: true, files: [] },
    branch: "feat/unified-review",
    worktreePath: "/repo/.worktrees/feat",
    checkpoints: [
      { id: "cp-1", conversationId: "conv-1", label: "Before edit", snapshotRef: "abcdef1234567890", filesChanged: 1, createdAt: "2026-12-03T00:00:00Z" },
    ],
    annotationsByKey: {
      [key]: [
        { id: "ann-1", filePath: "src/demo.ts", startLine: 2, endLine: 2, quotedLines: ["const beta = 3;"], comment: "Use named constant" },
      ],
    },
    loading: false,
    mutating: false,
    error: null,
    feedback: {},
  });

  const html = render("zh-CN", h(ui.ReviewPane, {
    visible: true,
    conversationId: "conv-1",
    workspaceCwd: "/repo",
    onSendAnnotations: () => {},
    onInitGit: async () => {},
    onQuoteDiffLine: () => {},
    onOpenFileInPane: () => {},
    hooksCount: 2,
    hooksSlot: h("div", { "data-testid": "injected-hooks" }, "Hooks body"),
  }));

  // 3 scopes visible
  assert.ok(html.includes(zh("review.scopeWorkingTree")));
  assert.ok(html.includes(zh("review.scopeThisTurn")));
  assert.ok(html.includes(zh("review.scopeConversation")));
  // Branch & worktree context in header
  assert.ok(html.includes("feat/unified-review"), "branch name must appear in ReviewPane header");
  // Localized status badge (not raw English "modified" in zh-CN)
  assert.ok(html.includes(zh("review.statusModified")), "file status badge must be localized");
  // Sticky file header & Open in Files button
  assert.match(html, /sticky top-0/);
  assert.ok(html.includes('data-testid="review-open-file-src/demo.ts"'));
  // Code text is NOT inside a <button>
  const codeSpanMatch = html.match(/<button\b[^>]*>(?:(?!<\/button>)[\s\S])*?data-diff-code=""(?:(?!<\/button>)[\s\S])*?<\/button>/);
  assert.equal(codeSpanMatch, null, "code text must not be wrapped inside a <button>");
  assert.ok(html.includes('data-diff-gutter=""'), "line-number gutter button must exist");
  // Annotation anchored right below line 2 (BEFORE line 3 "const gamma = 4;")
  const betaIdx = html.indexOf("const beta = 3;");
  const annIdx = html.indexOf('data-testid="review-annotation-ann-1"');
  const gammaIdx = html.indexOf("const gamma = 4;");
  assert.ok(betaIdx > 0 && annIdx > betaIdx && annIdx < gammaIdx, "saved annotation must anchor directly below target line, before subsequent lines");
  // Checkpoints & Hooks collapsible sections
  assert.ok(html.includes('data-testid="review-checkpoints-toggle"'));
  assert.ok(html.includes('data-testid="review-hooks-toggle"'));

  // Empty diff collapses CommitFooter form to compact status line
  ui.useReviewStore.setState({
    workingTreeDiffText: "",
    diff: { scope: "working_tree", isGitRepo: true, files: [] },
  });
  const emptyHtml = render("en", h(ui.ReviewPane, {
    visible: true,
    conversationId: "conv-1",
    workspaceCwd: "/repo",
    onSendAnnotations: () => {},
    onInitGit: async () => {},
  }));
  assert.ok(emptyHtml.includes('data-testid="review-commit-collapsed"'), "CommitFooter must collapse when 0 files");
  assert.ok(!emptyHtml.includes('data-testid="review-commit-subject"'), "commit subject input must be hidden when 0 files");
  assert.ok(emptyHtml.includes('data-testid="review-push-button"'), "Push action remains available in compact footer");

  // FanoutComparisonBar renders diff via DiffView (no <pre data-testid="fanout-branch-diff">)
  ui.useFanoutStore.setState({
    owner: "conv-1",
    starting: false,
    outcome: null,
    selectedBranchId: "b1",
    mutating: false,
    error: null,
    lateError: null,
    session: {
      runId: "r1",
      conversationId: "conv-1",
      status: "completed",
      mergeOutcome: null,
      branches: [{
        branchId: "b1",
        modelId: "gpt-6.1-terra",
        status: "completed",
        verificationStatus: "passed",
        durationMs: 1200,
        totalTokens: 500,
        changedFiles: ["src/demo.ts"],
        reply: "Done",
        diff: samplePatch,
        error: null,
      }],
    },
  });
  const fanoutHtml = render("en", h(ui.FanoutComparisonBar, { conversationId: "conv-1" }));
  assert.ok(fanoutHtml.includes('data-testid="fanout-branch-diff"'));
  assert.doesNotMatch(fanoutHtml, /<pre[^>]*data-testid="fanout-branch-diff"/, "FanoutComparisonBar must use DiffView instead of raw <pre>");
  assert.ok(fanoutHtml.includes('data-diff-code=""'), "FanoutComparisonBar must render via unified DiffView");
  assert.ok(fanoutHtml.includes(en("review.statusModified")));

  // SplitWorkspace puts dirty dot on Review tab and removes Diff tab
  ui.useWorkspaceStore.setState({
    byConversation: {
      "conv-1": {
        creation: null,
        status: {
          rootPath: "/repo", worktreePath: null, branch: "main", isGitRepo: true,
          dirtyCount: 2, changedFiles: ["a.ts", "b.ts"], contextFiles: [], checkpoints: [],
        },
        hooks: [],
        loadingStatus: false,
        loadingHooks: false,
        mutating: false,
        error: null,
      },
    },
  });
  const splitHtml = render("en", h(ui.SplitWorkspace, {
    open: true, isOverlay: false, isDragging: false, resolvedTheme: "light", tab: "review",
    onTabChange: () => {}, onClose: () => {}, onBrowserNotice: () => {}, onOpenFolder: () => {},
    onOpenLocalPreview: () => {}, activeConvId: "conv-1", workspaceCwd: "/repo", workspaceBranch: "main",
    spaces: [], spacesError: null, onRetrySpaces: async () => {}, activeSpaceId: null,
    onSelectSpace: () => {}, onAllocateSpace: async () => null, onReleaseSpace: async () => {},
    onRunBrowserActions: async () => ({}), lastExecResult: null, artifact: null,
  }));
  const reviewTabBtn = splitHtml.match(/<button\b[^>]*>[^<]*<svg[\s\S]*?Review[\s\S]*?<\/button>/)?.[0] ?? "";
  assert.ok(reviewTabBtn.includes("bg-accent-warm"), "dirty dot must live on the Review tab");
  assert.ok(!splitHtml.includes(">Diff<"), "Diff tab must be removed from SplitWorkspace");
});

test("[UI-ERG-06] real Chromium: code text is drag-selectable, gutter click quotes/annotates, Open in Files routes to Files, and maximize respects top banners", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  await mkdir(CACHE_DIR, { recursive: true });
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-ui-erg-06-dom-"));
  let browser;
  let bodyError;
  try {
    const entryDir = await mkdtemp(path.join(CACHE_DIR, "dom-entry-"));
    const entry = path.join(entryDir, "entry.tsx");
    await writeFile(entry, `
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { ReviewPane } from "@/features/review/ReviewPane";
import { useReviewStore } from "@/features/review/store";
import { SplitWorkspace } from "@/app/SplitWorkspace";
import type { SplitPaneTab } from "@/core/layoutModel";

const PATCH = [
  "diff --git a/src/hello.ts b/src/hello.ts",
  "index 1111111111111111111111111111111111111111..2222222222222222222222222222222222222222 100644",
  "--- a/src/hello.ts",
  "+++ b/src/hello.ts",
  "@@ -1,2 +1,2 @@",
  " const greeting = 'hi';",
  "-export const value = 1;",
  "+export const value = 42;",
].join("\\n");

const w = window as unknown as Record<string, unknown>;
w.quotes = [];
w.openedFiles = [];

useReviewStore.setState({
  owner: "c1",
  scope: "working_tree",
  workingTreeDiffText: PATCH,
  diff: { scope: "working_tree", isGitRepo: true, files: [] },
  branch: "main",
  worktreePath: null,
  checkpoints: [],
  loading: false,
  mutating: false,
  error: null,
  feedback: {},
});

function Harness() {
  const [tab, setTab] = useState<SplitPaneTab>("review");
  return (
    <I18nProvider initialLocale="en">
      <div style={{ height: "100vh", display: "flex", flexDirection: "column" }}>
        <div id="top-banner" style={{ height: "36px", flexShrink: 0 }}>Banner</div>
        <div id="top-nav" style={{ height: "48px", flexShrink: 0 }}>TopNav</div>
        <div data-workspace-region="dock" style={{ flex: 1, minHeight: 0, display: "flex", position: "relative" }}>
          <div data-workspace-region="tools" style={{ flex: 1, minHeight: 0, display: "flex" }}>
            <SplitWorkspace
              open
              isOverlay={false}
              isDragging={false}
              resolvedTheme="light"
              tab={tab}
              onTabChange={setTab}
              onClose={() => {}}
              onBrowserNotice={() => {}}
              onOpenFolder={() => {}}
              onOpenLocalPreview={() => {}}
              activeConvId="c1"
              workspaceCwd="/repo"
              workspaceBranch="main"
              onFileReference={(q) => (w.quotes as string[]).push(q)}
              spaces={[]}
              spacesError={null}
              onRetrySpaces={async () => {}}
              activeSpaceId={null}
              onSelectSpace={() => {}}
              onAllocateSpace={async () => null}
              onReleaseSpace={async () => {}}
              onRunBrowserActions={async () => ({} as never)}
              lastExecResult={null}
              artifact={null}
            />
          </div>
        </div>
        <div id="standalone-review">
          <ReviewPane
            visible
            conversationId="c1"
            workspaceCwd="/repo"
            onSendAnnotations={() => {}}
            onInitGit={async () => {}}
            onQuoteDiffLine={(q) => (w.quotes as string[]).push(q)}
            onOpenFileInPane={(p) => (w.openedFiles as string[]).push(p)}
          />
        </div>
      </div>
    </I18nProvider>
  );
}

createRoot(document.getElementById("root")!).render(<Harness />);
`);
    const outFile = path.join(dir, "bundle.js");
    await bundleBrowserIife(entry, { outFile, globalName: "UiErg06Harness" });
    const htmlPath = path.join(dir, "index.html");
    await writeFile(htmlPath, `<!doctype html><html><body style="margin:0"><div id="root"></div><script src="file://${outFile}"></script></body></html>`);

    browser = await startTestChromium(executable, path.join(dir, "profile"));
    const page = await browser.open(`file://${htmlPath}`);
    await page.call("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await until(() => page.evaluate(`!!document.querySelector('#standalone-review [data-diff-code]')`), "ReviewPane rendered DiffView");

    // 1. Selecting code text via DOM Range works cleanly and code span has no ancestor <button>
    assert.equal(
      await page.evaluate(`document.querySelector('#standalone-review [data-diff-code]').closest('button') === null`),
      true,
      "code text must not sit inside a <button>",
    );
    const selectedText = await page.evaluate(`(() => {
      const code = document.querySelectorAll('#standalone-review [data-diff-code]')[2];
      const range = document.createRange();
      range.selectNodeContents(code);
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
      return sel.toString();
    })()`);
    assert.equal(selectedText, "export const value = 42;");

    // 2. Clicking the line-number gutter opens the quote/annotation accessory and quotes with Git blob revision
    await page.evaluate(`document.querySelectorAll('#standalone-review [data-diff-gutter]')[2].click()`);
    await until(() => page.evaluate(`!!document.querySelector('#standalone-review [data-testid="review-quote-line"]')`), "gutter click opens quote action");
    await page.evaluate(`document.querySelector('#standalone-review [data-testid="review-quote-line"]').click()`);
    const quotes = await page.evaluate(`window.quotes`);
    assert.equal(quotes.length, 1);
    assert.ok(quotes[0].includes("2222222222222222222222222222222222222222"), `quote must include full Git blob revision: ${quotes[0]}`);

    // 3. Clicking "Open in Files" invokes callback with relPath
    await page.evaluate(`document.querySelector('#standalone-review [data-testid="review-open-file-src/hello.ts"]').click()`);
    assert.deepEqual(await page.evaluate(`window.openedFiles`), ["src/hello.ts"]);

    // 4. Maximizing SplitWorkspace with a 36px top banner + 48px TopNav positions <aside> at top >= 84px (never covering TopNav at 48px!)
    await page.evaluate(`document.querySelector('[data-workspace-region="tools"] button[aria-label="Maximize workspace"]').click()`);
    await until(() => page.evaluate(`(() => {
      const aside = document.querySelector('[data-workspace-region="tools"] aside');
      return aside && parseInt(aside.style.top || "0", 10) >= 84;
    })()`), "maximized SplitWorkspace must clear both the 36px top banner and 48px TopNav");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
