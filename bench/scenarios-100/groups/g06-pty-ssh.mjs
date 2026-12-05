// 职责：登记真实 PTY、进程组、局域网限制和本机 SSH 场景。
// 边界与依赖：SSH 自动化只连接独立本机 sshd，缺远端环境明确记录。
// 核心不变量：字符顺序、行列和退出来自真实进程，不用固定回显替代。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, appCase, sequence } from "../lib/execution.mjs";
import { terminalInteraction } from "../../app-eval/terminal.mjs";
import { lanTerminal } from "../../app-eval/lan.mjs";
export const S051 = scenario("S051", "真实 PTY 创建交互与 stdout", "All", "PTY", rustCase("drivers", "pty_sessions", "pty_accepts_input_resizes_and_cleans_up_on_exit"));
export const S052 = scenario("S052", "逐字符高频输入与网络延迟保序", "Cursor", "PTY", nodeCase("tests/terminal-input-order-real.test.mjs", "APP-QA-PTY-ORDER-01"));
export const S053 = scenario("S053", "浏览器 resize 与真实 stty 行列相等", "Cursor", "PTY", appCase(() => terminalInteraction(3), r => ({ resizes: r.rounds.length })));
export const S054 = scenario("S054", "非零退出错误态及跨 OS 读边界 UTF-8", "All", "PTY", sequence(rustCase("drivers", "pty_sessions", "empty_invalid_failure_and_cancel_states_are_real"), rustCase("drivers", "pty_sessions", "pty_stream_preserves_utf8_split_across_os_reads")));
export const S055 = scenario("S055", "后台脱离必须审批且拒绝保留归属", "Codex", "PTY", rustCase("app", "pty_commands", "interactive_terminal_requires_local_peer_and_explicit_detach_approval"));
export const S056 = scenario("S056", "Stop 与 Kill 回收孙进程组", "All", "PTY", sequence(rustCase("drivers", "pty_sessions", "killing_interactive_shell_also_ends_its_background_job_group"), rustCase("drivers", "pty_sessions", "stop_delivers_term_and_drains_the_shells_final_output")));
export const S057 = scenario("S057", "局域网终端 ACC-040 与禁用横幅", "All", "WebUI", appCase(lanTerminal));
export const S058 = scenario("S058", "SSH Profile CRUD、host key 与错误恢复", "All", "WebUI", nodeCase("tests/ssh-environment-real.test.mjs", "environment switcher connects, browses", "真实本机 sshd；远端 Linux 验收不在自动化内"));
export const S059 = scenario("S059", "删除 SSH Profile 与在途命令竞态清理", "All", "Security", sequence(rustCase("core", "lib", "delete_cancels_parallel_commands_and_awaits_their_actual_remote_exit"), rustCase("server", "cli_shutdown_ssh", "http_shutdown_cancels_ssh_before_waiting_for_its_inflight_handler")));
export const S060 = scenario("S060", "SSH 转发创建取消与服务生命周期", "All", "HTTP_API", rustCase("drivers", "ssh_r12_tests", "r12_live_local_sshd_control_master_port_forward_and_cancel", "真实本机转发与取消；应用完整重启不自动恢复需另附观察"));
