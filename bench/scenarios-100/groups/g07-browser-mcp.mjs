// 职责：登记浏览器、电脑控制与 MCP 插件十项场景。
// 边界与依赖：真实只读驱动探针，写操作需要独占测试窗口，插件运行真实协议。
// 核心不变量：不使用个人浏览器，不向用户桌面发送动作，不用替身驱动冒充实机。
import { scenario } from "../lib/schema.mjs";
import { rustCase, sequence } from "../lib/execution.mjs";
import { egoProbe, cuaProbe, unavailable } from "../lib/probes.mjs";
import { httpMcp, unknownMcp, tamperedMcp } from "../lib/plugins.mjs";
export const S061 = scenario("S061", "ego-browser 就绪与隔离 TaskSpace 环境", "CREAO.ai", "WebUI", egoProbe);
export const S062 = scenario("S062", "HandedOff 接管期间自动动作拒绝", "All", "Security", unavailable("缺少本次独占 Ego 测试配置，无法创建并接管真实 TaskSpace；未以假 ego 进程替代"));
export const S063 = scenario("S063", "cua-driver 版本、健康与权限只读探针", "CREAO.ai", "Security", cuaProbe);
export const S064 = scenario("S064", "CUA 后台投递与前台声明", "Codex", "Security", unavailable("没有独占桌面测试窗口；未向个人窗口派发后台或前台动作"));
export const S065 = scenario("S065", "CUA stop_epoch 零送达不变量", "All", "Security", unavailable("没有独立 CUA daemon 与测试窗口；不能触发用户驱动的全局急停"));
export const S066 = scenario("S066", "CUA 崩溃写操作不自动重放", "All", "Security", unavailable("没有可终止的独占 CUA 进程；未杀用户实际驱动或用协议替身冒充崩溃验收"));
export const S067 = scenario("S067", "真实 MCP stdio 发现、调用与重启", "Codex", "PiKernel", rustCase("app", "card5_plugins_e2e", "card5_1_app_restart_enabled_plugin_lazily_starts_and_succeeds"));
export const S068 = scenario("S068", "Streamable HTTP MCP 握手发现调用", "CREAO.ai", "PiKernel", httpMcp);
export const S069 = scenario("S069", "MCP 未知工具断连超时 fail-closed", "All", "PiKernel", sequence(unknownMcp, ctx => httpMcp(ctx, "disconnect"), ctx => httpMcp(ctx, "timeout")));
export const S070 = scenario("S070", "插件篡改诊断 PLG-050 与启动拒绝", "All", "Security", tamperedMcp);
