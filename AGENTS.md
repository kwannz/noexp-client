# noexp 协作边界

- **仓库权威**：Rust + React 桌面/Web 客户端；本仓唯一权威，下游副本 `sub2api/clients/noexp`，网关契约只在 `sub2api/docs/noexp-client/` 维护。
- **门禁验收**：改后须通过 `pnpm check && pnpm test` 及 `node bench/run.mjs` 必过项；交付须经真机四态实测，缺环境记“未测”不伪造。
- **人工红线**：禁自主 `git tag` 或未经要求 `git push`；禁抄袭 GPL-3.0 代码；优先复用既有实现而非复制样板。
