// 职责：登记插话、队列、取消、并行工作树与多角色隔离场景。
// 边界与依赖：直接运行真实 pi、Git 与既有完整应用集成测试。
// 核心不变量：完成、拒绝、取消及失败回收都由产品路径产生。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, legacyCase, sequence } from "../lib/execution.mjs";
import { runReliability } from "../../scenarios/reliability.mjs";
export const S041 = scenario("S041", "运行中 Steer 到达下一次模型请求", "Codex", "PiKernel", rustCase("app", "integration", "card6_r6_r7::r6_inject_delivers_mid_run_between_tool_calls"));
export const S042 = scenario("S042", "FollowUp 队列增改删与顺序续跑", "Codex", "PiKernel", rustCase("app", "integration", "card6_r6_r7::r6_queue_crud_ordering_and_completion_dispatch"));
export const S043 = scenario("S043", "取消收敛并回收实际子进程", "Codex", "PiKernel", rustCase("app", "kernel_contract", "contract_a_cancel_reaps_process_tree_with_zero_orphans"));
export const S044 = scenario("S044", "B8/B9 上游卡死与首包超时恢复", "All", "HTTP_API", legacyCase(runReliability, ["B8", "B9"]));
export const S045 = scenario("S045", "三工作树并行修改和合并隔离", "Codex", "PiKernel", rustCase("app", "integration", "r15_parallel_three_agents_edit_same_file_merge_with_checkpoint_and_zero_leftovers"));
export const S046 = scenario("S046", "Fanout Discard 取消与零分支残留", "Codex", "PiKernel", rustCase("app", "integration", "r15_discard_cancels_running_fanout_and_leaves_zero_worktrees_or_branches"));
export const S047 = scenario("S047", "子代理失败不合入与取消回收", "Codex", "PiKernel", rustCase("app", "hotpath_speed_props", "delegate_worktree_skips_unverified_merge_preserves_failed_merge_and_cleans_up_on_cancel"));
export const S048 = scenario("S048", "群聊角色轮次归属与失败状态", "CREAO.ai", "PiKernel", rustCase("app", "integration", "group_chat::group_round_routes_each_member_to_its_model_and_reports_every_end_state"));
export const S049 = scenario("S049", "侧聊与主聊草稿运行和历史隔离", "Codex", "WebUI", nodeCase("tests/side-chat-real.test.mjs", "two chat panes keep their drafts"));
export const S050 = scenario("S050", "默认模式、Plan 禁写与待审批快照", "All", "Security", sequence(rustCase("app", "integration", "card6_1_modes_u8_and_yolo_preconditions"), rustCase("app", "integration", "plan_mode_gate::plan_mode_write_and_commit_are_refused_identically_by_app_and_core"), nodeCase("tests/pending-asks-real.test.mjs", "P9-ASK-SNAPSHOT")));
