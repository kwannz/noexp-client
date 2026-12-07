Back to [[plans/03-ui-ia-redesign/overview]]

# 阶段 4：统一智能体中心（`/apps`）与单 Bot 私聊策略闭环

## 目标

在零 SQLite DDL 破坏与严守前端 `features/` 零互引的前提下，把分散在 `/apps` 角色页与 `GroupRoomModal` 里的两套智能体心智整合到统一「智能体中心（`/apps`）」；同时彻底修复两项由对抗评审暴露的真实语义断层：响应式同步 `SavedBotProfile` 并无条件持久化 `homeConversationId`，以及让单智能体私聊（Home）真正执行后端角色提示词、工具白名单、MCP 开关与私有记忆宫殿。

## 变更范围

- **共享响应式预设存储下沉（`src/features/chat/groupBotMeta.ts` -> `src/core/groupBotMeta.ts`）**：
  - 将 `BotProfileMeta` 编解码、`SavedBotProfile`、`resolveBotAvatarColor`、`botInitials` 下沉至 `src/core/groupBotMeta.ts`，并新增轻量响应式 Zustand store（`useSavedBotsStore`，兼容既有 `localStorage` 键 `noexp.orca.savedBots.v1` 并监听跨标签页 `storage` 事件），确保常驻挂载的 `/apps` 与 `GroupRoomModal` 实时同步不陈旧。
  - 删除原 `src/features/chat/groupBotMeta.ts`，同步更新全部生产调用与 `tests/props/group-bot-meta.test.mjs`。
- **单智能体私聊（Home）真实策略闭环（`src/app/useGroupRoomActions.ts`、`src/features/chat/GroupMembersBar.tsx`、`src/App.tsx`）**：
  - **无条件写回 `homeConversationId`**：修复原 `App.tsx:516-533` 仅在活跃群聊内才回写 `homeConversationId` 的缺陷；无论从 `/apps` 还是从群聊房间打开 Bot 私聊，一律写回 `useSavedBotsStore`（若在群聊中亦同步写回该房间成员元数据），杜绝重复创建 `Bot · Home` 会话。
  - **单 Bot 房间实现真实能力隔离（零 DDL）**：新建 Bot 私聊（Home）时，调用既有 `save_group_bots(conv.id, [bot])`（`crates/store/src/conversations.rs` 原生支持 1–8 名 Bot），使每一轮私聊都经过 `crates/app/src/pi/group.rs::resolve_group_bot_turn_policy`，100% 真实生效 `meta.role -> resolve_agent_role`、`l3_prompt`、`allowed_tools`、`meta.system_prompt`、`allow_mcp` 与成员独立记忆宫殿。
  - **单 Bot 私聊 UI 极简呈现**：当 `groupBotCount === 1` 时，侧栏归入普通对话（不误归为多人「房间」），对话顶部隐藏多人轮询/并行/主持人下拉，仅展示极简智能体身份头与设置入口。
- **统一智能体中心（`src/features/roles/RolesDrawer.tsx`、`src/app/toolServices.ts`、`src/features/chat/GroupRoomModal.tsx`）**：
  - 保留路由 `/apps` 兼容现有书签与基准，导航与页面标题统一为「智能体（Agents）」。
  - **禁止复制第二套 Bot 编辑表单**：页面清晰分为两区：
    1. **可复用智能体预设**：订阅 `useSavedBotsStore` 展示已保存智能体卡片（头像、专长、模型、绑定角色、MCP 状态），提供「打开私聊（Home）」「带此预设新建群聊」「删除预设」动作；新建/修改成员统一复用既有 `GroupRoomModal` 单一表单。
    2. **能力与委派角色**：保留内置 5 角色与自定义 `custom_agent_roles` 全量只读/复制/编辑/工具白名单/确认删除闭环，新增「以此角色发起群聊 / 创建预设」按钮；顺手清理 `RolesDrawer.tsx` 的内联 `tr()` 旁路。
  - `ToolServicesContext` 注入 `openBotHomeChat` 与 `openGroupCreateWithPreset` 回调，严守 `features/roles ↛ features/chat|app`。

## 数据结构与契约

- 零 SQLite DDL 变更；复用 `conversation_bots`（1–8 人）与 `custom_agent_roles`；内置角色只读不可删与后端 `Escalation` 工具拦截不变量保持不变。
- `useSavedBotsStore` 与 `noexp.orca.savedBots.v1` 保持向后兼容格式。

## 验收标准

### 静态检查
- `pnpm check` 24 项全过（零跨 feature 引用、零孤立导出）、`pnpm typecheck`、`pnpm build` 通过，同步三语快照。
- **同阶段同步更新测试**：`tests/props/group-bot-meta.test.mjs`、`tests/creao-orca-room-and-skills-real.test.mjs`、`tests/p9-chrome-real.test.mjs` 及新增的单 Bot Home 策略与持久化回归测试全过。

### 运行时验证
- 在真实应用进入 `/apps`：
  - 复制内置只读角色创建自定义受限角色，发起带该角色的群聊并保存为预设，验证 `/apps` 立即响应出现该预设；
  - 从 `/apps` 点击该预设的「打开私聊（Home）」，发送消息验证后端真实按该角色策略执行（且界面不露出多余多人模式下拉）；切回 `/apps` 再次点击「打开私聊（Home）」，验证精准复用同一 `homeConversationId` 不重复建房；
  - 删除自定义角色与预设，验证二次确认与同步刷新正常。
