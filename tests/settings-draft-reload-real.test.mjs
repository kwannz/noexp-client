// 职责：守护设置草稿在真实浏览器重载后的恢复与显式放弃边界。
// 边界与依赖：复用应用层验收场景，驱动生产前端与真实 SQLite 服务。
// 核心不变量：重载不能静默丢失未保存规则，保留草稿不能提前提交配置。
import test from "node:test";
import { settingsDraftReload } from "./helpers/settingsDraft.mjs";

test("APP-QA-SETTINGS-DRAFT-01 real settings keeps the uncommitted draft across reload", { timeout: 120000 }, settingsDraftReload);
