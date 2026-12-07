# 切片 M1：内核契约、多源凭据、无损迁移与绑定

返回 [[plans/04-multi-provider-deepseek/overview]]

## 改动文件

- 新增 `crates/kernel/src/providers.rs`（3–6 行中文文件头）并从 `crates/kernel/src/lib.rs` 导出：`ProviderApiKind`、`ModelProviderConfig`、`BUILTIN_DEEPSEEK_PROVIDER_ID`、`default_provider_id()`、`resolve_model_target(cfg, model_id)`、ID/URL/重复 origin（`CFG-012`）校验；TS 导出整数字段一律用 `u32`/`i32`（零 `bigint`）。
- `crates/kernel/src/types.rs`：仅增量添加 `GlobalConfig.providers: Vec<ModelProviderConfig>`（`#[serde(default)]`）与 `ModelSpec.provider_id: String`（保留原有 `ModelSpec.provider` 不动）。
- `crates/kernel/src/pi.rs` 与 `crates/kernel/src/ports.rs`：`PiProxyRunSpec` 增加 `provider_id: String`；`SecretStore` 增加 `get/set/delete_api_key_for_origin`；`CredentialProvider` 增加 `resolve_provider_credentials(&self, provider_id: &str)`。
- `crates/store/src/secrets.rs`：复用现有 `GatewayDocument { v: 1, gateways: BTreeMap<String, StoredSlot> }` 实现按 origin 分槽读写删，保留 0600 权限与锁内重读合并。
- `crates/store/src/migrations/mod.rs` 与 `crates/store/src/sqlite.rs`：新增 `PROVIDERS_DDL`（`model_providers` 与 `provider_catalog_cache`），将 `upgrade_history_schema` 扩展为 `upgrade_known_schema` 原地原子升级 `BASELINE_DDL` 与 `BASELINE_DDL + HISTORY_DDL`（精确匹配 `SchemaFingerprint`，零 `.bak.<ts>` 重置）。
- `crates/app/src/{wiring,dispatch,command_registry,pi/credentials}.rs` 与 `crates/app/tests/export_bindings.rs`：`SqliteCatalogPersistence` 改写 `provider_catalog_cache`；`get_config` 剥离全部供应商 `api_key` 明文；`save_config` 原子落槽并拦截 `CFG-012`；`test_gateway_connection` 支持可选 `provider_id`；运行 `pnpm gen:bindings` 更新 `src/core/bindings.ts`。

## 验收与属性测试

- `proptest` 覆盖多源 `.noexp_secret` 并发合并与 0600 权限、以及 `resolve_model_target` 全称规约。
- 迁移测试覆盖 `BASELINE` 与 `BASELINE+HISTORY` 原地升级且零 `.bak` 文件、零 SQLite 明文密钥。
- `cargo fmt --all -- --check`、`cargo test -p kernel -p store -p app --lib`、`node scripts/gen-bindings.mjs --check`、`pnpm typecheck`、`pnpm check` 全绿。
