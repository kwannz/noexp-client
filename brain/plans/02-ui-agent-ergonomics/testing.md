# 跨阶段测试与真机验收策略

返回 [[plans/02-ui-agent-ergonomics/overview]]

## 自动化测试分层

1. **静态与仓库门禁（每阶段必跑）。**
   - `pnpm check` 验证单文件 1,000 行上限、`src/features/*` 零互引、零裸 `console.*`、`--dur-*` 动效令牌、三语 i18n 与快照对齐及无孤儿导出。
   - `pnpm typecheck` 通过；阶段 5 同步运行 `pnpm gen:bindings`（经 `scripts/gen-bindings.mjs` 调用 `cargo test -p app --lib`）确认零漂移且零 `bigint`。
2. **真实 DOM 测试与 SSR 测试严格分工（禁止用静态 HTML 字符串冒充交互测试）。**
   - **SSR 测试**（`tests/models-catalog.test.mjs`、`tests/shell-ux.test.mjs`、`tests/r14b-routing-ui.test.mjs`、`tests/ui-audit-fixes.test.mjs`）：只测纯渲染输出、容错回退、属性与本地化文案。
   - **真实 Chromium 集成测试**（基于 `tests/helpers/chromium.mjs`，如 `tests/tool-registry-real.test.mjs`、`tests/creao-composer-commands.test.mjs`、`tests/creao-global-search-real.test.mjs`、`tests/tool-panes-real.test.mjs`）：覆盖点击外部收起、`Escape` 脏表单拦截、CJK IME 组合键守卫、1180px 视口自动收起侧栏、行号点击批注与正文拖选复制。
3. **属性测试与 `fast-check` 衔接。**
   - 当前 `package.json` 未安装 `fast-check`。轨道 A 对 `src/core/diff.ts` 与 `src/ui/useCommandList.ts` 先用 Node 内置测试框架覆盖结构化随机用例与边界组合；待计划 01 阶段 2 正式引入 `fast-check` 后，在同一测试文件中升级为全称属性断言（涵盖 diff 解析守恒、`useCommandList` 索引边界与阶段 5 的流式工具摘要合并幂等性）。
4. **文档与台账同步（`AGENTS.md`）。**
   - 每个阶段落盘对应的 `docs/fix-ledger.md` 编号（`UI-ERG-01..11`）并同步更新 `docs/CHANGELOG.md` 与 `README.md`。

## 真实浏览器视觉验证（`ego-browser` / `control-ui`）

按各阶段实际触及面做针对性截图与交互走查，不搞机械全矩阵空转：

- **阶段 1：** 复现并验证 5 个 Bug 场景（脏 Settings 按 Escape、推理强度弹层点外部收起、1180px 打开分屏自动收起侧栏、流式点击入队拦截本地命令）。
- **阶段 2：** Paper & Ink 浅色与深色模式检查 `ReviewPane` 与 `FanoutComparisonBar` 增删对比度、长文件滚动吸顶、正文拖选复制、批注紧贴目标行下方以及 `working_tree` / `this_turn` / `conversation` 三种范围切换。
- **阶段 3：** 1440px 与 820px 核对欢迎页留白、非欢迎页顶部单行工作区上下文条、以及流式带草稿态下 Composer 底部不乱折行。
- **阶段 4：** 全键盘走查 `⌘K` 搜索过滤、方向键选模型与跳工具、中文输入法组合态按 Enter 与 Escape 不误触发。
- **阶段 5 与 6：** 针对真实多工具会话核对实时工具摘要跳动、展开懒加载完整输出、断线重放一致、刷新页面持久化恢复与多回合思考块折叠。

## 真机与基准验收（`AGENTS.md` 完成定义）

- 运行 `node bench/run.mjs`，确认必过项零新增失败。
- 每个触及的 UI 面板在桌面壳（Tauri）与浏览器/局域网壳（`crates/server`）下均覆盖成功、失败、取消、空状态四种场景。
- 涉及真实模型网关（`ai.noexp.net`）的阶段仅读取应用已保存凭据；远端 SSH 仅使用 `NOEXP_ACCEPT_SSH_HOST` 指定主机；缺少凭据或环境变量时如实记为“未测”，绝不跳过或伪造。
