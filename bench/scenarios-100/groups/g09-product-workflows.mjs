// 职责：登记产品导航、通知、记忆检索与工作流十个场景。
// 边界与依赖：真实生产浏览器和 SQLite，Qdrant 仅证明本地密钥生命周期。
// 核心不变量：视觉矩阵保留六种组合，数值必须来自模型或数据库。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, appCase, sequence } from "../lib/execution.mjs";
import { sidebar, routes } from "../lib/ui.mjs";
import { visualMatrix, settingsDraftReload } from "../../app-eval/visual.mjs";
import { searchTiming } from "../../app-eval/performance.mjs";
export const S081 = scenario("S081", "50px 侧栏快捷键、焦点和草稿保持", "CREAO.ai", "WebUI", sidebar);
export const S082 = scenario("S082", "Settings 未保存草稿关闭刷新保护", "CREAO.ai", "WebUI", appCase(settingsDraftReload));
export const S083 = scenario("S083", "通知铃铛真实审批、任务与 token 统计", "CREAO.ai", "WebUI", nodeCase("tests/p9-chrome-real.test.mjs", "P9-CHROME"));
export const S084 = scenario("S084", "角色插件技能直达与持久化 CRUD", "CREAO.ai", "WebUI", sequence(routes, nodeCase("tests/skills-catalog-real.test.mjs", "GOV-019")));
export const S085 = scenario("S085", "三语双视口全页溢出和截图矩阵", "CREAO.ai", "WebUI", appCase(visualMatrix, r => ({ combinations: r.combinations, observations: r.observations.length })));
export const S086 = scenario("S086", "中英文全局搜索与 C4 实测延迟", "All", "WebUI", sequence(appCase(searchTiming, r => ({ conversations: r.conversations })), rustCase("store", "integration", "global_search::")));
export const S087 = scenario("S087", "真实 SQLite 一万条中文记忆召回", "CREAO.ai", "HTTP_API", rustCase("store", "memory_recall_bench", "bench_p7_embedded_palace_10k_chinese_recall_short_fallback_and_parallel_palaces"));
export const S088 = scenario("S088", "Qdrant 宫殿独立密钥创建销毁", "CREAO.ai", "Security", rustCase("app", "integration", "creating_a_qdrant_palace_writes_a_0600_key_file_and_nothing_into_the_single_secret_store", "本地真实宫殿与密钥生命周期；外部 Qdrant 服务未配置，网络适配未测"));
export const S089 = scenario("S089", "Workflow 计划审批运行与配置防漂移", "CREAO.ai", "WebUI", sequence(nodeCase("tests/creao-workflow-run-real.test.mjs", "in the running app an approved plan"), nodeCase("tests/workflow-snapshots-real.test.mjs", "a waiting run keeps the approved revision")));
export const S090 = scenario("S090", "定时任务注册、手动运行失败及取消", "CREAO.ai", "PiKernel", rustCase("app", "scheduler_e2e", "phase2a_skills_multitags_and_background_scheduler_wake_real_harness_runner"));
