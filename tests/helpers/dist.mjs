/**
 * 职责：为需要完整前端 dist/ 产物的端到端测试提供只读预构建产物复用与单测直跑回退。
 * 边界与依赖：位于 tests/helpers 夹具层，优先读取 scripts/test-ts.mjs 导出的 NOEXP_TEST_DIST_DIR，未设置时回退真实 vite build。
 * 核心不变量：返回的 distDir 仅允许只读挂载给 server；预构建目录必须包含有效 index.html，否则回退真实构建。
 */
import { existsSync } from "node:fs";
import path from "node:path";
import { build } from "vite";

/**
 * Returns a ready-to-serve production `dist/` directory for end-to-end tests.
 * Reuses `NOEXP_TEST_DIST_DIR` when prebuilt by `scripts/test-ts.mjs`; otherwise builds into `fallbackDir`.
 */
export async function ensureTestDistDir(fallbackDir) {
  const prebuilt = process.env.NOEXP_TEST_DIST_DIR?.trim();
  if (prebuilt) {
    const resolved = path.resolve(prebuilt);
    if (existsSync(path.join(resolved, "index.html"))) return resolved;
  }
  await build({ logLevel: "silent", build: { outDir: fallbackDir, emptyOutDir: true } });
  return fallbackDir;
}
