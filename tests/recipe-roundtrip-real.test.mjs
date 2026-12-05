// 职责：守护配方下载文件经过真实浏览器重新导入后的持久内容。
// 边界与依赖：复用应用层验收流程，实际运行 server、SQLite 和 Chromium。
// 核心不变量：不以源码或固定返回值代替下载、导入、错误与空状态。
import test from "node:test";
import { recipeRoundTrip } from "../bench/app-eval/recipes.mjs";
test("APP-QA-BENCH-01 recipe download, file import, invalid and empty states", { timeout: 120000 }, recipeRoundTrip);
