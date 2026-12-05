// 职责：登记同内核 CLI 与 JSONL RPC 的十个独立场景。
// 边界与依赖：实际 noexp 二进制与真实 pi，凭据和工作区均在临时目录。
// 核心不变量：校验退出码、实际流事件、审批写盘与取消回收，不只检查文本常量。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, sequence } from "../lib/execution.mjs";
import { cliProbe, cliPrompt } from "../lib/cli.mjs";
export const S071 = scenario("S071", "release noexp status 真实配置状态", "Codex", "CLI", ctx => cliProbe(ctx, "status"));
export const S072 = scenario("S072", "release noexp diagnose 真实诊断", "Codex", "CLI", ctx => cliProbe(ctx, "diagnose"));
export const S073 = scenario("S073", "CLI login 拒绝与中断取消", "Codex", "CLI", nodeCase("tests/cli-login-real.test.mjs", "actual CLI login (declined|cancelled)"));
export const S074 = scenario("S074", "release CLI 单次提示完整标准输出", "Codex", "CLI", cliPrompt);
export const S075 = scenario("S075", "CLI 空白和非法参数在存储前拒绝", "Codex", "CLI", rustCase("server", "cli_rpc", "binary_help_and_invalid_arguments_do_not_open_storage"));
export const S076 = scenario("S076", "RPC Prompt 流事件与相对 cwd Plan", "Codex", "RPC", rustCase("server", "cli_rpc", "binary_prompt_and_rpc_stream_real_gateway_answers"));
export const S077 = scenario("S077", "RPC Steer 与 FollowUp 真实模型接收", "Codex", "RPC", sequence(rustCase("server", "cli_rpc", "rpc_steer_reaches_the_next_model_request_inside_the_running_turn"), rustCase("server", "cli_rpc", "rpc_success_and_follow_up_use_real_pi_and_persist_both_turns")));
export const S078 = scenario("S078", "RPC Ask/ResolveAsk 控制真实文件写入", "Codex", "RPC", rustCase("server", "cli_rpc", "rpc_resolve_ask_controls_real_file_write_and_rejects_unknown_request"));
export const S079 = scenario("S079", "RPC stdout 背压时快速取消清理", "Codex", "RPC", rustCase("server", "cli_hardening", "blocked_stdout_still_consumes_cancel_and_reclaims_pi"));
export const S080 = scenario("S080", "RPC 畸形 JSON 与 EOF 及共享密钥文件", "Codex", "RPC", sequence(rustCase("server", "cli_rpc", "binary_status_and_rpc_empty_and_error_states_are_real_json"), nodeCase("tests/cli-login-real.test.mjs", "actual CLI login success")));
