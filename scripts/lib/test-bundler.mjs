/**
 * 职责：为 Node/TS 测试提供基于 esbuild 的高速 SSR 模块打包、浏览器 IIFE 打包与 Tailwind CSS 复用加载。
 * 边界与依赖：位于 scripts/lib 公共测试辅助层，复用 vite 已安装的 esbuild 与项目既有 postcss/tailwindcss，不修改产品代码。
 * 核心不变量：SSR 打包保持 `@/` 别名、`liveZustand` 语义与 node_modules external 一致；优先读取预编译 CSS 环境变量并在单测直跑时透明回退。
 */
import { createRequire } from "node:module";
import { mkdir, readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const srcRoot = path.join(repoRoot, "src");

let cachedEsbuild = null;
function getEsbuild() {
  if (!cachedEsbuild) {
    const req = createRequire(import.meta.url);
    const viteEntry = req.resolve("vite");
    cachedEsbuild = createRequire(viteEntry)("esbuild");
  }
  return cachedEsbuild;
}

/** End the process-wide compiler when an isolated test worker has finished all builds. */
export function stopTestBundler() {
  getEsbuild().stop();
}

const LIVE_ZUSTAND_SHIM = [
  `import React from "react";`,
  `import { createStore } from "zustand/vanilla";`,
  `const identity = (arg) => arg;`,
  `export function useStore(api, selector = identity) {`,
  `  const get = () => selector(api.getState());`,
  `  return React.useSyncExternalStore(api.subscribe, get, get);`,
  `}`,
  `const createImpl = (createState) => {`,
  `  const api = createStore(createState);`,
  `  const useBoundStore = (selector) => useStore(api, selector);`,
  `  Object.assign(useBoundStore, api);`,
  `  return useBoundStore;`,
  `};`,
  `export const create = (createState) => (createState ? createImpl(createState) : createImpl);`,
].join("\n");

function aliasAndCssPlugin() {
  return {
    name: "noexp-test-alias-and-css",
    setup(build) {
      build.onResolve({ filter: /^@\// }, (args) =>
        build.resolve(`./${args.path.slice(2)}`, { resolveDir: srcRoot, kind: args.kind }),
      );
      build.onResolve({ filter: /\.css$/ }, (args) => ({
        path: args.path,
        namespace: "noexp-empty-css",
      }));
      build.onLoad({ filter: /.*/, namespace: "noexp-empty-css" }, () => ({
        contents: "",
        loader: "js",
      }));
    },
  };
}

function liveZustandPlugin() {
  return {
    name: "noexp-ssr-live-zustand",
    setup(build) {
      build.onResolve({ filter: /^zustand$/ }, () => ({
        path: "zustand",
        namespace: "noexp-ssr-live-zustand",
      }));
      build.onLoad({ filter: /.*/, namespace: "noexp-ssr-live-zustand" }, () => ({
        contents: LIVE_ZUSTAND_SHIM,
        loader: "js",
        resolveDir: repoRoot,
      }));
    },
  };
}

function resolveExternalFromRepoPlugin() {
  return {
    name: "noexp-external-from-repo",
    setup(build) {
      build.onResolve({ filter: /^[^./]/ }, (args) => {
        if (args.path.startsWith("node:") || args.path.startsWith("@/") || args.path === "zustand") return null;
        try {
          const resolved = import.meta.resolve(args.path);
          return { path: resolved, external: true };
        } catch {
          return null;
        }
      });
    },
  };
}

/**
 * Bundles a TypeScript/TSX entry for Node ESM SSR execution using esbuild.
 * Keeps `node_modules` external (with optional live-Zustand virtual shim) for ~20-50x faster builds than Vite SSR.
 */
export async function buildSsrBundle(outDir, entryPath, outFileName, { liveZustand = false } = {}) {
  const resolvedOutDir = path.resolve(outDir);
  await mkdir(resolvedOutDir, { recursive: true });
  const outfile = path.join(resolvedOutDir, outFileName);
  const plugins = [aliasAndCssPlugin()];
  if (liveZustand) plugins.push(liveZustandPlugin());
  // When outDir lives outside the repo (e.g. os.tmpdir()), Node cannot walk up to repo/node_modules;
  // rewrite bare package imports to canonical file:// URLs resolved from the repo instead.
  const outsideRepo = resolvedOutDir !== repoRoot && !resolvedOutDir.startsWith(`${repoRoot}${path.sep}`);
  if (outsideRepo) plugins.push(resolveExternalFromRepoPlugin());
  await getEsbuild().build({
    entryPoints: [path.resolve(entryPath)],
    bundle: true,
    format: "esm",
    platform: "node",
    jsx: "automatic",
    packages: "external",
    outfile,
    plugins,
    logLevel: "silent",
  });
  return outfile;
}

/**
 * Bundles a browser test harness entry into an IIFE script via esbuild.
 * When `outFile` is omitted, returns the generated JS code string in memory.
 */
export async function buildBrowserIife(entryPath, { outFile, globalName = "TestHarness" } = {}) {
  const write = Boolean(outFile);
  if (write) await mkdir(path.dirname(path.resolve(outFile)), { recursive: true });
  const result = await getEsbuild().build({
    entryPoints: [path.resolve(entryPath)],
    bundle: true,
    format: "iife",
    globalName,
    platform: "browser",
    target: ["es2021", "chrome105"],
    jsx: "automatic",
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    plugins: [aliasAndCssPlugin()],
    write,
    ...(write ? { outfile: path.resolve(outFile) } : {}),
    logLevel: "silent",
  });
  if (write) return path.resolve(outFile);
  const chunk = result.outputFiles?.[0]?.text;
  if (!chunk) throw new Error(`esbuild did not produce output for ${entryPath}`);
  return chunk;
}

let cachedTailwindCss = null;

/** Compiles `src/index.css` with Tailwind CSS once and returns the CSS string. */
export async function compileTailwindCss() {
  const [{ default: postcss }, { default: tailwindcss }] = await Promise.all([
    import("postcss"),
    import("tailwindcss"),
  ]);
  const cssPath = path.join(srcRoot, "index.css");
  const configPath = path.join(repoRoot, "tailwind.config.ts");
  const source = await readFile(cssPath, "utf8");
  const result = await postcss([tailwindcss(configPath)]).process(source, { from: cssPath });
  return result.css;
}

/**
 * Returns compiled Tailwind CSS for browser harness tests.
 * Uses prebuilt `NOEXP_TEST_TAILWIND_CSS` when available, falling back to on-demand compilation.
 */
export async function loadTestTailwindCss() {
  if (cachedTailwindCss !== null) return cachedTailwindCss;
  const prebuilt = process.env.NOEXP_TEST_TAILWIND_CSS?.trim();
  if (prebuilt) {
    cachedTailwindCss = await readFile(path.resolve(prebuilt), "utf8");
    return cachedTailwindCss;
  }
  cachedTailwindCss = await compileTailwindCss();
  return cachedTailwindCss;
}
