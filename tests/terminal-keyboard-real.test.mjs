// 职责：验证真实 PTY 启动后键盘输入、尺寸同步和后台控制。
// 边界与依赖：复用生产浏览器验收场景，不替换 xterm 或 portable-pty。
// 核心不变量：会话状态刷新不得重建输入控件并吞掉用户输入。
import test from "node:test";
import { terminalInteraction } from "../bench/app-eval/terminal.mjs";

test("APP-QA-PTY-INPUT-01 APP-QA-RESIZE-MEASURE-01 real keyboard and ten viewport resizes match the PTY", { timeout: 90000 }, () => terminalInteraction(10));
