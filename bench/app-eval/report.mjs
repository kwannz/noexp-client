// 职责：将实测结果转换为可复核的能力对照和旧基准分诊报告。
// 边界与依赖：仅消费本次执行数据；对照来源是产品官方说明，不含竞品性能推测。
// 核心不变量：缺口保留 FAIL/GAP，未执行保留 UNTESTED，不合成虚假的综合分数。
export const comparisonBoundary = "Codex/Cursor 是能力维度参照；未在相同硬件和工作负载实测竞品性能，不能声称更快或全面等价。";
export const references = [
  { title: "OpenAI：Codex 并行任务、worktrees 与 diff 评审", url: "https://openai.com/index/introducing-the-codex-app/", accessed: "2026-12-05" },
  { title: "OpenAI：Codex CLI 与共享会话", url: "https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan", accessed: "2026-12-05" },
  { title: "Cursor：规则、Agent 终端和 Review changes", url: "https://cursor.com/changelog/0-49", accessed: "2026-12-05" },
  { title: "Cursor：共享 Agent 终端与上下文用量", url: "https://cursor.com/changelog/1-3", accessed: "2026-12-05" },
];

export const triage = [
  ["H1", "契约缺口", "独立 verifier 认可文本结论即可 verified=true；原基准要求持久证据引用，当前未强制。保持失败，不把自然语言结论伪作存储引用。", "crates/app/src/pi/delegate.rs"],
  ["H3", "基准协议修复", "原脚本把 verifier/rework 请求计为 worker；已区分实际请求，保留并发、逆序完成与结果保序断言。", "bench/scenarios/delegation.mjs"],
  ["H4", "基准协议修复", "原 verifier 收到不合规文本而拒绝修改，隔离区按设计清理。现在读取真实文件并返回 JSON；另测通过合入/拒绝隔离。", "tests/delegate-working-tree-real.test.mjs"],
  ["G4", "未承接策略", "自动压缩在 pi 会话配置中关闭；旧触发/摘要截断策略未承接。不能建议直接开关而不验证历史与存档一致性。", "crates/app/src/pi/turn_exec.rs"],
  ["G5", "体验缺口", "HTTP 400 超窗后自动压缩并重试尚未接入。保留失败及 CTX-OVF-01；需连同上下文与历史契约设计后开启。", "crates/app/src/pi/turn_exec.rs"],
  ["C7", "未承接策略", "完整非 quick 历史增长场景实际运行；自动压缩关闭时不会出现旧压缩指标。", "bench/scenarios/performance.mjs"],
  ["T2", "旧生命周期未承接", "旧基准等待 plugin 类型后台任务及 may_still_be_running；pi MCP 路径未投影该旧登记，不能声称语义等价。", "bench/scenarios/truthfulness.mjs"],
  ["T3", "真实性提示缺口", "pi Done 当前未填 grounding_warnings，旧数字证据警告规则未承接；现有 strictGrounding 设置不能补足此缺口。", "crates/app/src/pi/sequencer.rs"],
  ["R11", "旧能力未承接", "旧 watch_regex 后台输出匹配和 system:background_cmd 自动唤醒未接入 pi；实际 PTY 后台保留/Stop/Kill 另测。", "bench/scenarios/r14c-r11.mjs"],
  ["R14d", "辅助模型策略关闭", "本地即时标题仍执行，旧辅助模型 JSON 精修与事件未承接；没有后台精修调用证据时继续失败。", "bench/scenarios/card6-modes-r14d.mjs"],
].map(([id, classification, conclusion, source]) => ({ id, classification, conclusion, source }));

const escape = (value) => String(value ?? "—").replaceAll("|", "/").replaceAll("\n", " ");
const json = (value) => escape(JSON.stringify(value));
const reference = (row) => row ? `${row.status}；${row.measured?.artifact ?? row.measured?.log ?? `${row.id} 原始数据`}` : "UNTESTED：本次范围未执行";

export function markdown(card) {
  const byId = new Map(card.rows.map((row) => [row.id, row]));
  const benchmark = byId.get("F-full-benchmark")?.measured;
  const benchRows = new Map((benchmark?.rows ?? []).map((row) => [row.id, row]));
  const old = (id) => { const row = benchRows.get(id); return row ? `${row.status}：${row.measured}` : "UNTESTED"; };
  const startup = byId.get("A-startup")?.measured;
  const stream = byId.get("A-streaming")?.measured;
  const search = byId.get("A-search")?.measured;
  const table = [
    ["启动与可输入", "App/CLI 交互入口", "IDE 交互入口", startup ? json(startup) : reference(byId.get("A-startup"))],
    ["首字延迟 L1", "响应等待", "响应等待", old("L1")],
    ["60Hz 主线程 / 历史重渲染", "流式聊天", "流式聊天", stream ? `主线程 p50/p95 ${stream.mainThreadP50Ms.toFixed(3)}/${stream.mainThreadP95Ms.toFixed(3)}ms；App=${stream.appRenders}，历史=${stream.historicalRenders}；长任务=${stream.longTasks.length}；掉帧率=${(stream.droppedFrameRatio * 100).toFixed(2)}%；网关增量=${stream.deltasDuringMeasurement}，实际事件=${stream.actualDeltaPackets}` : reference(byId.get("A-streaming"))],
    ["搜索 C4", "任务检索", "工作区检索", `${old("C4")}；应用端 ${search ? json(search) : "UNTESTED"}`],
    ["大历史 C5 / 流吞吐 C3", "长会话", "长会话", `${old("C5")}；${old("C3")}`],
    ["文件上下文 / 规则 / IME", "文件与项目指令", "@ 上下文与规则", `${reference(byId.get("B-mentions"))}；${reference(byId.get("B-coding"))}`],
    ["Git hunk / undo redo / 崩溃恢复", "diff 评审与工作树", "Review changes", `${reference(byId.get("B-coding"))}；${reference(byId.get("B-wal"))}`],
    ["交互终端 / 后台 / LAN", "终端工作流", "共享 Agent 终端", `${reference(byId.get("B-terminal"))}；${reference(byId.get("B-lan"))}`],
    ["队列 / 插话 / 审批 / 并行任务", "多任务与 worktrees", "Agent 任务", `${reference(byId.get("C-controls"))}；${old("R15")}`],
    ["配方文件导出 / 导入", "可复用任务", "可复用规则与技能", reference(byId.get("D-recipes"))],
    ["同内核 CLI / RPC / 登录", "Codex CLI", "终端入口参照", `${reference(byId.get("C-cli"))}；${reference(byId.get("D-gtm-ssh"))}`],
    ["凭据 / 沙箱 / 零泄漏", "权限边界", "权限边界", `${reference(byId.get("E-redteam"))}；${reference(byId.get("E-stability"))}；S1 ${old("S1")}；资源 ${json(card.resources)}`],
    ["双尺寸三语与草稿", "桌面工作流", "IDE 工作流", `${reference(byId.get("A-visual"))}；${reference(byId.get("B-settings"))}`],
  ];
  const rows = card.rows.map((row) => `| ${row.id} | ${row.name} | ${row.status} | ${row.seconds.toFixed(2)} | ${escape(row.error?.message ?? row.measured?.reason ?? row.measured?.log ?? "见 scorecard.json")} |`).join("\n");
  const problems = triage.map((item) => `| ${item.id} | ${benchRows.get(item.id)?.status ?? "UNTESTED"} | ${item.classification} | ${item.conclusion} | \`${item.source}\` |`).join("\n");
  return `# 应用层验收评分卡\n\n提交：\`${card.sha}\`；开始：${card.startedAt}；范围：${json(card.scope)}。\n\n${comparisonBoundary}\n\n命令：\`pnpm bench:app\`（默认构建生产产物，执行全量非 quick 基准）。单独调试：\`pnpm bench:app --only=A-streaming\`。\n\n| 编号 | 真实场景 | 结果 | 秒 | 证据 / 错误 |\n|---|---|---|---:|---|\n${rows}\n\n## Codex / Cursor 能力维度对照\n\n| 维度 | Codex App/CLI 参照 | Cursor IDE 参照 | noexp 本次实测 |\n|---|---|---|---|\n${table.map((row) => `| ${row.map(escape).join(" | ")} |`).join("\n")}\n\n官方能力说明（访问日期 2026-12-05）：${references.map((item) => `[${item.title}](${item.url})`).join("；")}。这些来源仅支持能力维度，不提供本报告的性能阈值或竞品分数。\n\n## 旧评分项分诊\n\n| 编号 | 本次结果 | 分类 | 结论 | 根因位置 |\n|---|---|---|---|---|\n${problems}\n\n## 未测边界\n\n${(card.external ?? []).map((item) => `- **${item.id}：${item.status}** — ${item.reason}`).join("\n")}\n\n## 证据与口径\n\n- 截图：\`screenshots/\`；浏览器性能：\`streaming.json\`、\`streaming-trace.json\`；完整后端基准：\`benchmark.json\`。\n- 真实 SQLite/Git/PTY/pi、生产前端与独立 Chromium 均未替换。外部模型/OAuth 服务使用允许的本地 HTTP 协议对端，不能代表公网模型质量或真实账号可用性。\n- 主线程耗时来自 CDP trace 的 60Hz 窗口；rAF 间隔单列，不能把 16.7ms 刷新周期当作 JS 工作时间。200 条历史中仅视口内节点挂载，挂载数量见 calibration。\n- 冷启动指独立应用目录和浏览器配置；未清空 OS 文件缓存。RSS 记录有限轮次趋势，不声称无限时长无泄漏。\n- 原生 Kani/TLC 未执行时只保留 SKIP-NATIVE；有环境条件的 skipped/ignored 明列于日志和 JSON。\n`;
}
