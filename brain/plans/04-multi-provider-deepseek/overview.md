# 计划 04：DeepSeek API Key 与多模型供应商并行支持

返回 [[plans/index]]

## 目标与已锁定产品决策

- 内置 **DeepSeek** 供应商预设（`id: "deepseek"`，默认 `base_url: "https://api.deepseek.com/v1"`，`api_kind: OpenAiCompletions`，允许编辑地址并支持一键恢复默认，强制 HTTPS 与 SSRF 校验）。
- 同步提供 **添加 OpenAI 兼容供应商** 能力，支持多供应商同时启用与并发调用。
- NOEXP 官方主网关（`id: "noexp"`）与裸模型 ID（如 `gpt-6.1-terra`）保持 100% 向后兼容，门禁 #21 保持全绿。
- 非 NOEXP 供应商模型 ID 统一加前缀 `<provider_id>/<upstream_model_id>`（如 `deepseek/deepseek-chat`、`deepseek/deepseek-reasoner`），通过 `kernel::resolve_model_target(cfg, model_id)` 路由。
- 当未配置 NOEXP 密钥且 `default_model` 仍为出厂 `gpt-6.1-terra` 时，DeepSeek 目录同步成功后自动采用首个对话模型（如 `deepseek/deepseek-chat`）并展示状态提示。

## 核心安全与架构不变量

- `ADR-017 / STO-NO-KEYCHAIN-01`：复用 `.noexp_secret` 按规范化 origin 分槽存储（Unix 0600、锁内重读合并、零 SQLite 密钥、零 OS Keychain）。
- `ADR-018`：保持唯一 `127.0.0.1` `PiGatewayProxy` 监听端口，零新增环回端口，零修改 `sidecar/pi-extension/noexp.ts` 与固定 `pi` 清单。
- OAuth 刷新（`try_refresh_oauth_once`）仅对 `slot.provider_id == "noexp"` 触发，绝不对 DeepSeek 401 误刷。
- 所有外置供应商请求走 `HttpModelClient` 的 `PinnedResolver` 与 `redirect::Policy::none()`；日志与错误帧强制脱敏当前供应商原始密钥。
- `crates/kernel/src/types.rs` 接近 1,500 行上限，新增供应商类型与校验逻辑必须独立新建 `crates/kernel/src/providers.rs`。

## 垂直切片索引

- [[plans/04-multi-provider-deepseek/slice-m1-kernel-store]]：内核契约、`.noexp_secret` 多源分槽、SQLite 原地无损迁移与绑定导出。
- [[plans/04-multi-provider-deepseek/slice-m2-net-proxy]]：`crates/net` Chat Completions 适配器、并行目录同步与单代理多上游路由。
- [[plans/04-multi-provider-deepseek/slice-m3-pi-parallel]]：`pi` 非冲突 `models.json` 生成与多会话/群聊/Fanout 真并行。
- [[plans/04-multi-provider-deepseek/slice-m4-frontend-ui]]：设置页供应商卡片、模型面板分组、三语词条与全量回归验收。
- [[plans/04-multi-provider-deepseek/adversarial-review-verdict]]：三视角对抗性评审裁决与高/中危缺陷闭环修复记录。
