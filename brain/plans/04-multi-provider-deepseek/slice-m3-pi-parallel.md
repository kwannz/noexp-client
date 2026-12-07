# 切片 M3：`pi` 多供应商并行启动与会话/群聊/Fanout 隔离

返回 [[plans/04-multi-provider-deepseek/overview]]

## 改动文件

- `crates/app/src/pi/{config,runner,turn_exec,turn_sub,group,fanout,compaction}.rs`：
  - `config.rs` 在 `models.json` 中为主网关生成 `"noexp"`，为其他启用供应商生成非冲突 ID `"noexp-p-<provider_id>"`（避免撞上 `pi` 内置 `"deepseek"`），全部指向唯一本地 `proxy_base_url`（`api: "openai-responses"`，`apiKey: "closure-managed"`）。
  - 启动参数传 `--provider noexp-p-<provider_id> --model <upstream_model_id>`，绕开 `pi --model` 对 `/` 的歧义解析。
  - `PiProxyRunSpec` 按回合绑定解析出的 `provider_id` 与上游 `allowed_models`，使多会话、多 Bot 群聊（`group.rs`）与 Fanout 分支（`fanout.rs`）可跨 NOEXP 与 DeepSeek 真并行执行。
  - `aux_turn`、压缩（`compaction.rs`）、提交说明与提示词增强在无 NOEXP 密钥时正确回落至当前活跃对话的供应商与模型。
- 零修改 `sidecar/pi-extension/noexp.ts` 与 `third_party/pi/manifest.json`。

## 验收与测试

- 验证真实 `pi` 配置文件与启动参数生成。
- 跨 NOEXP + DeepSeek 双环回对端运行多会话、群聊与 Fanout 并行集成测试，验证各自命中正确上游与凭据。
- `cargo test -p app` 与 `pnpm check`（含 Gate #24）全绿。
