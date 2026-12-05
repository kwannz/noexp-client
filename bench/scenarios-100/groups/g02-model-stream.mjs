// 职责：登记模型目录、缓存、流式渲染与崩溃恢复十项实测。
// 边界与依赖：复用生产前端、真实 pi 与原有 C1/A5 基准契约。
// 核心不变量：吞吐、字节、渲染次数与持久化均取自实际运行。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, appCase, legacyCase } from "../lib/execution.mjs";
import { runModelsCatalog } from "../../scenarios/models-catalog.mjs";
import { runCrashRecovery } from "../../scenarios/run-recovery.mjs";
import { streamingTiming } from "../../app-eval/performance.mjs";
import { wsFallback, firstToken, burstMarkdown, markdownEdges, flushReload } from "../lib/streaming.mjs";
export const S011 = scenario("S011", "七个文本模型目录过滤与刷新", "All", "HTTP_API", legacyCase(runModelsCatalog, ["M1"]));
export const S012 = scenario("S012", "模型能力、上下文与推理强度元数据", "Codex", "WebUI", nodeCase("tests/reasoning-metadata-real.test.mjs", "SUB2API-ADAPT-SYNC-02"));
export const S013 = scenario("S013", "SQLite 目录缓存热读小于一毫秒", "Cursor", "HTTP_API", rustCase("app", "hotpath_speed_props", "sqlite_swr_catalog_persistence_survives_restart_under_1ms_and_persists_bg_refresh"));
export const S014 = scenario("S014", "WS 不可用回退 SSE 并显示 NET-015", "Codex", "HTTP_API", wsFallback);
export const S015 = scenario("S015", "C1 首字时延与本地开销采样", "All", "HTTP_API", firstToken);
export const S016 = scenario("S016", "20KB 以上 Markdown 突发完整绘制", "Cursor", "WebUI", burstMarkdown);
export const S017 = scenario("S017", "200 条历史中五百增量零历史重渲染", "Cursor", "WebUI", appCase(streamingTiming, r => ({ appRenders: r.appRenders, historicalRenders: r.historicalRenders, p95Ms: r.mainThreadP95Ms })));
export const S018 = scenario("S018", "未闭合围栏、嵌套反引号与表格", "Cursor", "WebUI", markdownEdges);
export const S019 = scenario("S019", "完成瞬间刷新保留正文及用量", "Codex", "WebUI", flushReload);
export const S020 = scenario("S020", "SIGKILL 后 journal 恢复与单一终态", "Codex", "HTTP_API", legacyCase(runCrashRecovery, ["A5"]));
