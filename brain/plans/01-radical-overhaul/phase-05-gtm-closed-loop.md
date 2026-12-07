# 阶段 5：`ai.noexp.net` GTM 客户端全闭环与默认首屏瘦身

返回 [[plans/01-radical-overhaul/overview]]

## 目标

在 Phase 4B 精简后的前端底座上落地 `ai.noexp.net` 零摩擦获客、激活与复购闭环（避免对旧首页和旧设置抽屉做两遍工）：新用户打开 `noexp` 即可在首页一键登录并查看真实余额或试用额度，看到本地能力真实就绪状态，余额不足时在对话内一键跳转充值并返回续跑，同时保持默认首屏干净克制。本阶段净增产品代码硬顶 **`<= +600` 行**（累计 `<= 68,700` 行）。

## 改动内容

- **共享账户状态层（`GTM-01`，`src/core/account/`、`src/App.tsx`）：**
  - 将 `src/features/settings/useNoexpAccount.ts` 与 `accountFlow.ts` 迁入公共层 `src/core/account/`（严守 `src/features/*` 零互引）。
  - 在 `src/App.tsx` 挂载单一账户状态实例向下透传，确保首屏引导卡、顶栏余额胶囊、对话内恢复按钮与设置弹窗共享同一真实状态且零重复轮询。
- **首屏一键登录与能力就绪条（`GTM-02`，`src/app/WorkspaceHome.tsx`）：**
  - 未登录态展示一键 **"Sign in with NOEXP"** 引导卡：自动读取 `suggestedDeviceName` 省去手动命名、实时显示授权阶段并提供复制链接与重新打开按钮、将手动粘贴 API Key 折叠至次级入口、登录完成后展示真实 `betaCredit` 试用额度或真实账户余额（拿不到余额时明示不可用，绝不写死或猜测数字）。
  - 引导卡下方展示精简能力就绪条：基于真实探测结果呈现 `ego lite`、`cua-driver`、`ssh`、`git` 四项能力状态（`ready` / `missing` / `permission_required`）与对应安装或授权引导。
- **顶栏常驻余额胶囊与对话内充值恢复闭环（`GTM-03`，`src/app/TopNav.tsx`、`src/features/chat/`）：**
  - 在 `TopNav.tsx` 右侧状态胶囊常驻展示真实余额、低余额告警与一键 **Top up**（调用 `ipc.openNoexpPage("purchase")`，遵循 `$5.00` 最低充值规则）。
  - 在 `src/features/chat/` 报错卡片按 `crates/net/src/gateway_refusal.rs` 返回的真实网关错误码挂载内联恢复按钮：`NET-055`/`NET-058`/`NET-059` 直达充值；`NET-050..053`/`ACC-006` 直达登录或修复 Key。
  - 窗口切回前台时自动触发防抖余额刷新，便于充值完成后原地续跑。
- **默认首屏减负与可分享配方（`GTM-04`，`src/app/WorkspaceHome.tsx`）：**
  - 首屏保留 4 张聚焦核心差异化的引导卡（工作区文件与 Git、`ego lite` 已登录浏览器、`cua-driver` 后台桌面、OpenSSH 与工作流）；Video、Narration、Transcription 与 Slides 收纳进 `/` 命令与 Preview 面板。
  - 暴露一键导出与导入配方入口，直接复用既有 CREAO-10 任务 JSON 与 Skill 格式，不新增自定义 schema，不修改 `sub2api` 后端。

## 关键数据结构

- `RecoveryAction`（`src/core/account/recovery.ts`）：`{ kind: "top_up" | "sign_in" | "open_settings", labelKey: string }`，由真实错误码确定性映射。
- `CapabilityReadinessItem`（`src/core/account/readiness.ts`）：`{ id: "ego" | "computer" | "ssh" | "git", state: "ready" | "missing" | "permission_required", detail: string | null }`。

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过（新增文案三语 `en`/`zhCN`/`zhTW` 齐备、零内部词、零 `as` 断言、`src/features/*` 零互引）。
- `node scripts/metrics.mjs` 确认本阶段净增严格 **`<= +600` 行**，累计诚实产品 LOC **`<= 68,700` 行**。

### 运行时验证
- `pnpm test:ts` 新增覆盖 8 个真实错误码映射（`NET-050..053`、`NET-055`、`NET-058`、`NET-059`、`ACC-006`）及 6 种账户状态（未登录、登录中、正常余额、低余额、余额不可用、LAN 态）的单测与属性校验。
- 用 `ego-browser` 在桌面宽屏与 390px 窄屏实测真实 `ai.noexp.net` 登录、余额胶囊展示、能力就绪条、以及环回网关返回 `NET-055` 后的对话内充值跳转与前台回焦刷新（覆盖成功、失败、取消、空状态）。
