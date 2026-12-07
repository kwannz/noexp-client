返回 [[plans/04-multi-provider-deepseek/overview]]

# 对抗性评审裁决（计划 04：DeepSeek 与多模型供应商并行支持）

## Intent

在严格守住 `ADR-017 / STO-NO-KEYCHAIN-01`（`.noexp_secret` 按规范化 origin 分槽 0600 隔离、SQLite 与 `sessionStorage` 零明文密钥、零 OS Keychain）与 `ADR-018`（单一 `127.0.0.1` `PiGatewayProxy`、零修改 `sidecar/pi-extension/noexp.ts` 与固定 `pi` 清单、OAuth 刷新仅限 `noexp`、单一 `PinnedResolver` 禁重定向客户端）的前提下，交付内置 DeepSeek 与自定义 OpenAI 兼容供应商的多源并行路由、无损原地迁移与前端分组交互闭环。

## Verdict: CONTESTED（高/中危项全量闭环修复并补齐属性测试后 PASS）

三路独立审查（Skeptic、Architect、Minimalist）交叉核验后定位出 4 项高危运行时/状态机缺陷与 4 项中低危热路径、协议兼容与重复代码问题；经主审裁决接受并已在本轮全部闭环修复且固化为 `proptest` / 单元测试与端到端回归。

## Findings

1. **[high] 流式工具调用增量拼接 `merge_fragment` 静默丢弃独立 `"{"` 分片导致写入代码损坏或 `NET-095`**
   - Lens: Skeptic
   - Principle: `fix-root-causes`, `prove-it-works`（不静默丢数据、修 Bug 必补属性测试）
   - 位置：`crates/net/src/chat_completions.rs:455, 462, 870-882`
   - 详情：SSE `delta.tool_calls[].function.arguments` 是增量流，而 `target` 恒以 `"{"` 开头，导致任何单字符 `"{"` 分片命中 `target.starts_with(fragment)` 被静默丢弃。
   - Recommendation: 删除 `merge_fragment`，字符串增量直接 `push_str` 拼接，非标 `Value::Object` 整体序列化替换，并新增 `proptest` 验证含独立 `"{"` 与嵌套 JSON 的任意切分流式还原逐字节一致。

2. **[high] 纯外置供应商二次保存被 `MDL-002`（`NOT_OFFERED`）死锁，且初始空会话未同步默认模型**
   - Lens: Skeptic, Architect
   - Principle: `prove-it-works`, `serialize-shared-state-mutations`
   - 位置：`crates/store/src/sqlite.rs:550-569, 726-735, 799-800`、`crates/app/src/dispatch.rs:165-179`、`src/app/useWorkspaceActions.ts:609-616`
   - 详情：`save_config` 硬编码将 `auxiliary_model` / `commit_model` 写回 `gpt-6.1-terra`，导致仅配外置供应商的用户在目录落库后二次保存必触发 `MDL-002`；同时初始空会话停留在 `gpt-6.1-terra` 且前端保存后未等待同步并刷新 `getConfig()`。
   - Recommendation: `save_config` 持久化有效 `auxiliary_model`/`commit_model` 并在无 NOEXP 密钥时自动采纳已缓存的外置聊天模型；`adopt_provider_default_model` 同步更新无根消息的空会话；`sync_gateway_models` 泛化至任意已启用外置供应商；前端 `handleSaveConfig` `await handleSyncModels(false)` 后刷新 `getConfig()`。

3. **[high] 外置供应商 Origin 未与主网关 `GATEWAY_ORIGIN` 互斥，且删源/改 URL 残留 `.noexp_secret` 孤儿密钥与脏缓存**
   - Lens: Skeptic, Architect
   - Principle: `boundary-discipline`, `ADR-017`
   - 位置：`crates/kernel/src/providers.rs:484-501`、`crates/store/src/sqlite.rs:754-812`
   - 详情：`validate_provider_origins` 未预占 `https://ai.noexp.net`，允许外置源撞槽主网关凭据；删除供应商或修改 `base_url` 未清理旧 origin 槽位与旧 `provider_catalog_cache`。
   - Recommendation: 在 `validate_provider_origins` 预置 `GATEWAY_ORIGIN` 冲突即报 `CFG-012`；`save_config` 对比旧 `model_providers` 清理无引用的旧 origin 密钥并失效变更源的目录缓存。

4. **[high] `provider.enabled == false` 停用开关在代理主链与配置生成路径被绕过**
   - Lens: Skeptic, Architect
   - Principle: `boundary-discipline`, `fix-root-causes`
   - 位置：`crates/app/src/pi/credentials.rs:36, 93-121`、`crates/app/src/pi/profile_models.rs:98-109`、`crates/net/src/sse.rs:593-619`
   - 详情：`attach_provider_keys`、`resolve_provider_credentials`、`build_profile_models` 与 `HttpModelClient::model_spec` 未校验 `provider.enabled`，停用后仍继续解析密钥或写入 `models.json`。
   - Recommendation: 在上述 4 处入口统一 fail-closed 校验 `provider.enabled`（分别跳过或返回 `CFG-018` / `NET-097`）。

5. **[medium] 外置供应商 `model_spec(..., false)` 绕过 `CatalogSwrCache` 热路径直连 `/models`，且无条件注入 `reasoning_content: ""` 破坏严格 OpenAI 兼容端点**
   - Lens: Skeptic, Architect
   - Principle: `prove-it-works`（消灭热路径同步网络阻塞）、协议边界正交
   - 位置：`crates/net/src/catalog.rs`、`crates/net/src/sse.rs:586-620`、`crates/net/src/chat_completions.rs:682-705`
   - Recommendation: 在 `CatalogSwrCache` 新增 `provider_directory` 接入内存 SWR 与 `SqliteCatalogPersistence`；仅当 `!assistant.reasoning.is_empty()` 或 DeepSeek/reasoner 工具回合才写入 `reasoning_content`。

6. **[medium] 前端 4 处重复实现供应商分组、设置草稿同步遗漏 `providers`、ID 长度上限漂移与 Rust 测试文件逼近 1000 行红线**
   - Lens: Minimalist, Skeptic
   - Principle: `subtract-before-you-add`, `boundary-discipline`
   - 位置：`src/core/models.ts`、`src/features/{models/ModelCommandPalette,chat/GroupRoomModal,fanout/FanoutLauncherModal,settings/SettingsDrawer,settings/ProvidersSection}.tsx`、`crates/core/src/context/compactor.rs:27-46`、`crates/net/src/chat_completions.rs:923-977`、`crates/app/src/dispatch_tests.rs`
   - Recommendation: 在 `src/core/models.ts` 收敛唯一 `formatProviderLabel` + `groupModelsByProvider`；对齐 `PROVIDER_ID_RE` 为 64 字符；`syncDraftFromConfig` 同步 `providers`/`defaultModel`；删除死包装 `compact_conversation_with_model` 与重复 `inline_proptests`；将供应商单测拆出至 `crates/app/src/dispatch_provider_tests.rs`。

## What Went Well

- **严格守住 ADR-017 与 ADR-018 安全边界**：复用 `.noexp_secret` `0600` 多源分槽与锁内代际合并，零 OS Keychain 读写、零 SQLite/`sessionStorage` 明文密钥；单 `127.0.0.1` `PiGatewayProxy` 按回合槽位隔离凭据与 `slot.provider_id == "noexp"` OAuth 刷新门控，零修改 `sidecar/pi-extension/noexp.ts` 与 `third_party/pi/manifest.json`。
- **SSRF 防护与 Crate DAG 清晰**：`crates/kernel/src/providers.rs` 覆盖非标 IPv4 与 NAT64/Teredo/IPv4-mapped IPv6 SSRF 校验并叠加 `PinnedResolver`；前端特性层保持零横向耦合。

## Lead Judgment

- **Findings #1–#6**：**全部接受**并已在本轮闭环修复，补齐 `streaming_tool_call_arguments_preserve_standalone_open_brace_and_nested_json`、`noexp_gateway_origin_is_reserved_as_cfg_012`、`pure_external_provider_repeated_saves_never_deadlock_and_purge_orphan_slots`、`non_deepseek_provider_omits_empty_reasoning_content_on_tool_calls` 与 `CFG-018` 停用拦截单测。
- **Architect #4（修改 `ModelStreamRequest::auxiliary` 在 NOEXP 有密钥时改走外部模型）**：**拒绝**。`crates/app/src/pi/runner.rs:464` 与术语表明确规定 NOEXP 网关配置就绪时辅助任务固定使用 `DEFAULT_MODEL_ID`，仅在无 NOEXP 密钥时回落至外置默认模型，属既定产品契约。
- **Minimalist #2c（删除 `ProviderApiKind::OpenAiResponses` 枚举分支）**：**拒绝**。该枚举值已写入 `PROVIDERS_DDL` 的 `CHECK` 约束并锁定进 `SchemaFingerprint::canonical()`，且已在 `src/core/bindings.ts` 导出，贸然删减会引发不必要的 Schema 指纹漂移。
