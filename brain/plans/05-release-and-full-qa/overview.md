# 计划 05：`v0.1.0` 公测发布与全量多维实测（含真实网关与后端压测）

> 目标：在零虚构、零凭据泄露与真实生产网关（`ai.noexp.net`）+ 真实 DeepSeek 双源环境下，完成全量基线、多供应商并行、多模态外设、后端并发与账单核对，以及 4 平台预构建与 `v0.1.0` 发布交接。

## 1. 已锁定发布与测试决策

1. **发布形态与受众**：通过 GitHub Releases（`kwannz/noexp`）面向早期开发者发布 `v0.1.0` 公测版（macOS Universal、Windows x64、Linux x64/arm64 + `latest.json` 更新源 + 本地 HTTP/CLI），不等待 Apple Developer ID 公证与 Windows Authenticode 签名，在发布说明中附 macOS 首次打开指引。
2. **新用户额度与商业模式（双轨）**：
   - 后端准备自助充值（严守 `$5.00` 最低充值门槛 + `0.6x` Fast 分组）或兑换码；
   - 客户端零门槛 BYOK：内置 DeepSeek 或自定义 OpenAI 兼容 API Key，可直接开箱使用。
3. **上游 Codex 额度与压测策略**：无视 Codex Token 额度限制，放开执行真实 `ai.noexp.net` 功能与并发压测；若主上游账号 `#1`（当前周配额 `92.0%`，剩余 `1` 次重置额度）触顶 100%，记录配额耗尽保护表现，随后走 `noexp-ops` 两阶段人工审批流使用重置额度或接入新上游账号，确保正式公测池子健康。
4. **真实凭据零明文注入**：启动默认特性（无 `test-gateway`、无 `NOEXP_TEST_MODE`）的隔离 `server` 实例，在 `ego-browser` 中打开「设置 → 账号与模型」后执行 `task.handOff()`，由用户在浏览器内直接完成 NOEXP OAuth PKCE 登录并填入真实 DeepSeek API Key，凭据直接落盘至 `0600` `.noexp_secret`，聊天记录零明文。
5. **四大战区全覆盖**：
   - **战区 A（确定性基线）**：`pnpm check --strict`、`pnpm verify:formal`、`pnpm test`、`pnpm bench:100`、`pnpm bench:app`。
   - **战区 B（双源 `pi v1.8.0` 与跨源并行）**：NOEXP × DeepSeek 实测 `codemode`、`tool_search`、`!cmd`/`!!cmd`、`/compact`、`/export`、3 层 Skills + `pstack`，以及 Orca 群聊与 Fanout 跨供应商真并行。
   - **战区 C（多模态、原生外设与反馈闭环）**：真实 `gpt-image-*` 生图、网页创作工坊预览、`/slide`、`ffmpeg` MP4 视频导出、`ego-browser` 浏览器自动化、`cua-driver` 桌面控制、本机 SSH、局域网模式与真实 `/api/v1/support/requests` 反馈上报；不安装 `whisper-cpp`，离线转写（CREAO-15）诚实记为“未测（缺 `whisper-cli`）”。
   - **战区 D（`ai.noexp.net` / `sub2api` 并发压测与运维对账）**：多流并发压测、`noexp-ops`（`status` / `traffic` / `logs sub2api` / `accounts`）遥测、8 位小数 `0.6x` Fast 分组扣费核对，以及主号触顶后的配额耗尽/重置演练。
6. **提交、同步与发布交接边界**：全部验收与 `pnpm package:mac` 打包审计通过后，同步 `/Volumes/ROG ESD-S1C Media/sub2api/clients/noexp`（排除 `bench/results/`），提交并执行已授权的 `git push origin main` 与 `.github/workflows/release.yml` 的 `workflow_dispatch` 4 平台预构建；**停在创建 `v0.1.0` tag 之前**，交接用户补齐缺失的 `PUBLIC_RELEASES_TOKEN` Secret 并自行打 tag。

## 2. 分阶段执行路线（Stage 0 – Stage 5）

### Stage 0：总计划落盘、真实网关 QA 服务启动与用户登录交接
- 落盘本计划并登记至 `brain/plans/index.md`。
- 检查 `dist/` 与 `scripts/pi-sidecar.mjs --prepare-bundle` 就绪状态。
- 编译默认特性（`features: []`，禁用 `test-gateway`）的 `server` 快照二进制。
- 启动隔离数据目录（`prod-qa-appdata/prod_qa.db`，避开 `noexp_workspace.db` 遗留迁移路径）的真实生产网关 QA 服务守护进程，不设置 `NOEXP_TEST_MODE` / `NOEXP_TEST_GATEWAY_ADDR`。
- 在 `ego-browser` 中打开该实例并进入「设置 → 账号与模型」，调用 `task.handOff()` 交接用户完成 NOEXP OAuth 登录与 DeepSeek API Key 保存。

### Stage 1：战区 A — 全量确定性基线验收
- 运行 `pnpm check --strict`、`pnpm verify:formal`、`pnpm test`、`pnpm bench:100`、`pnpm bench:app`。
- 记录全量门禁、形式化检验与基准得分，零新增失败。

### Stage 2：战区 B — 双源 `pi v1.8.0` 与跨供应商真并行实测
- 接管已鉴权的 `prod-qa-appdata` 会话，验证 NOEXP 与 DeepSeek 双源模型目录同步与 `.noexp_secret` `0600` 权限及零明文泄露。
- 实测 `pi v1.8.0` 核心能力（`codemode`、`tool_search`、`!cmd`/`!!cmd`、`/compact`、`/export`、3 层 Skills + `pstack`）。
- 实测 Orca 群聊与 Fanout 跨 NOEXP × DeepSeek 真并行执行、流式输出与取消/错误处理。

### Stage 3：战区 C — 多模态、原生外设与生产反馈闭环实测
- 实测 `gpt-image-*` 真实生图、网页创作工坊预览、`/slide` 演示文稿、`ffmpeg` MP4 导出。
- 实测 `ego-browser`、`cua-driver`、本机 SSH、局域网免口令访问与 CSRF/Origin 校验、真实 `/api/v1/support/requests` 反馈提交。
- 诚实记录 CREAO-15（`whisper-cli` 缺失）为“未测”。

### Stage 4：战区 D — `ai.noexp.net` / `sub2api` 并发压测与账单核对
- 发起多流并发请求压测真实 `ai.noexp.net` 网关，采集首字延迟、错误率与吞吐。
- 通过 `noexp-ops status`、`traffic`、`logs sub2api`、`accounts` 核对后端健康度与 8 位小数 `0.6x` Fast 分组扣费准确性。
- 若上游 `#1` 触顶 100%，记录配额保护行为，再按 `noexp-ops` 两阶段人工审批流程发起 `propose account.reset_quota` 并等待用户明确确认后执行 `approve`。

### Stage 5：本地打包审计、下游同步与 4 平台预构建交接
- 运行 `pnpm package:mac` 及 `--verify` 零凭据/归档完整性审计。
- 按文件树同步至 `/Volumes/ROG ESD-S1C Media/sub2api/clients/noexp`（排除 `bench/results/`）。
- 提交全部变更并执行已授权的 `git push origin main`，触发 `gh workflow run release.yml` 执行 4 平台预构建。
- 输出完整验收报告与最终发布清单，交由用户配置 `PUBLIC_RELEASES_TOKEN` 并创建 `v0.1.0` tag。

## 3. 安全与合规红线
- 版本锁定 `0.1.0`；严禁任何真实凭据或 API Key 入库、入日志或明文回显。
- 严禁触碰宿主用户真实 Application Support 目录或 OS Keychain。
- 严禁 Agent 自行执行 `git tag`；严禁在同一回合内连续执行 `noexp-ops propose` 与 `approve`。
