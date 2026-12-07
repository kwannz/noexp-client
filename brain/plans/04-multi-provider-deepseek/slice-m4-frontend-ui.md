# 切片 M4：前端供应商卡片、模型分组与全量 QA

返回 [[plans/04-multi-provider-deepseek/overview]]

## 改动文件

- `src/core/transport/index.ts`：`isGatewayConfigured` 在 NOEXP 网关或任一已启用且有密钥的供应商就绪时返回 `true`。
- 新增 `src/features/settings/ProvidersSection.tsx`（约 220 行，3–6 行中文文件头）：内置 DeepSeek 卡片（API Key 输入/隐藏/清除、可编辑 Base URL + 一键重置默认、启用开关、单源连通测试）与「添加供应商」表单（OpenAI 兼容，自定义 ID/名称/URL/Key/删除）。
- `src/features/settings/{SettingsDrawer.tsx,draftMemory.ts}`：将 `ProvidersSection` 挂载至「账号与模型」分类；`draftMemory.ts` 绝不将任何供应商明文 `apiKey` 写入 `sessionStorage`；`isSettingsDraftDirty` 与 `beforeunload` 覆盖供应商编辑态。
- `src/features/models/ModelCommandPalette.tsx`、`src/features/chat/{GroupRoomModal.tsx,groupBotMeta.ts}`、`src/features/fanout/FanoutLauncherModal.tsx`：按供应商分组清晰展示多源模型，支持群聊不同 Bot 与 Fanout 不同分支并行选用不同供应商模型。
- `src/core/i18n/catalog/system.ts` 与 `tests/data/i18n-catalog-snapshot.json`（及 `tests/i18n-catalog.test.mjs` 变更注释）：补齐三语词条并精确同步快照，零禁用内部术语。

## 验收与测试

- `fast-check` 属性测试验证 `draftMemory` 永不持久化任意供应商 `apiKey` 以及 `isGatewayConfigured` 全真值表。
- 1440×900 真实 Chromium 验收设置页配置 DeepSeek + 新增自定义供应商、单源测试、模型面板分组切换、群聊/Fanout 跨供应商并行选择，并截取前后对比图。
- `pnpm typecheck`、`pnpm build`、`pnpm check`（24/24）、`cargo test --workspace` 与全量 Node/Chromium 套件全绿。
