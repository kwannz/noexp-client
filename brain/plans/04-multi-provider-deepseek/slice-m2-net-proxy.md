# 切片 M2：`crates/net` Chat Completions 适配与单代理并发路由

返回 [[plans/04-multi-provider-deepseek/overview]]

## 改动文件

- 新增 `crates/net/src/chat_completions.rs`（约 260 行）：在 `HttpModelClient::stream_turn` 中实现 `ProviderApiKind::OpenAiCompletions`。
  - 将 `ModelStreamRequest`（`instructions`、`input` 消息、`reasoning`、`function_call` 合并为带 `reasoning_content` 的 `assistant` 消息以兼容 `deepseek-reasoner` 多轮工具调用、`function_call_output` 转 `role: "tool"`、`tools` schema、`stream: true`、`stream_options: { include_usage: true }`）准确转换。
  - 将 SSE `choices[0].delta.{reasoning_content|reasoning, content, tool_calls}` 与 `usage`（含 DeepSeek `prompt_cache_hit_tokens` 映射为 `cached_tokens`）汇入既有 `on_parsed`、`StreamAttemptOutput` 与 `ResponsesSseEncoder`。
- `crates/net/src/{lib,sse,catalog,pi_gateway_proxy,outbound}.rs`、`crates/app/src/pi/credentials.rs`、`crates/app/src/diagnose.rs`：
  - `PiGatewayProxy` 的 `ActiveRunSlot` 绑定 `provider_id` 与上游 `allowed_models`，按每回合令牌独立路由上游与凭据，零全局可变活动供应商状态。
  - `try_refresh_oauth_once` 严格限定仅 `slot.provider_id == "noexp"`；`collect_secret_material` 脱敏当前供应商密钥与回合令牌。
  - `sync_gateway_models` / `list_models` 用 `join_all` 并行拉取全部已启用且配好密钥的供应商目录，单源失败不阻断其余源；`published_context_window` 为 `deepseek-chat` / `deepseek-reasoner` 映射 `Some(128_000)`；`diagnose` 在仅配 DeepSeek 时通过连通探测。

## 验收与测试

- 启动双环回真实模拟对端（Server A `/v1/responses` + Server B `/v1/chat/completions` 输出 `reasoning_content`、`tool_calls`、`prompt_cache_hit_tokens`），并发发起双供应商代理回合，验证零跨密钥泄漏、DeepSeek 401 不触发 NOEXP OAuth、错误日志密钥全脱敏。
- `proptest` 覆盖 Responses 到 ChatCompletions 消息与工具调用合并边界。
- `cargo test -p net -p app --lib` 与 `pnpm check` 全绿。
