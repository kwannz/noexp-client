// 职责：登记真实多文件修改、逐块审阅与撤销重做耐久性。
// 边界与依赖：生产命令、Git 和 SQLite WAL；不会修改用户工作区。
// 核心不变量：字节级索引核验与崩溃边界测试保留原有强断言。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase } from "../lib/execution.mjs";
import { reviewHunks } from "../lib/review.mjs";
export const S031 = scenario("S031", "纯聊天惰性 checkpoint 零开销", "Cursor", "PiKernel", rustCase("app", "integration", "turn_checkpoint_plain_folder::gateway_arrival_observes_checkpoint_and_its_measured_cost"));
export const S032 = scenario("S032", "首次写入 checkpoint 与多文件 diff", "Cursor", "PiKernel", rustCase("app", "hotpath_speed_props", "proptest_lazy_checkpoint_materializes_at_most_once_strictly_before_first_mutating_tool"));
export const S033 = scenario("S033", "多 hunk 逐块 Accept 精确暂存", "Cursor", "HTTP_API", ctx => reviewHunks(ctx, false));
export const S034 = scenario("S034", "Reject 保留已接受 hunk 和索引字节", "Cursor", "HTTP_API", ctx => reviewHunks(ctx, true));
export const S035 = scenario("S035", "分支重试与轮次 checkpoint 所有权", "Cursor", "PiKernel", rustCase("app", "p9_history_ownership", "mapped_branches_and_retries_restore_the_original_turn_checkpoint"));
export const S036 = scenario("S036", "Composer undo 与真实 pi 会话同步", "Cursor", "WebUI", nodeCase("tests/p9-history-composer-real.test.mjs", "P9-HISTORY-UI"));
export const S037 = scenario("S037", "redo 跨重启恢复文件与会话", "Cursor", "PiKernel", rustCase("app", "p9_undo", "undo_redo_restores_files_and_visible_history_across_restart"));
export const S038 = scenario("S038", "UndoIntent 六个崩溃边界自动收敛", "All", "PiKernel", rustCase("app", "p9_undo", "abrupt_exit_at_each_durable_boundary_recovers_once_and_keeps_redo"));
export const S039 = scenario("S039", "活动运行拒绝回滚与工作区提交", "All", "PiKernel", rustCase("app", "integration", "review_active_run::rollback_revert_and_commit_are_refused_while_the_chat_has_a_run_in_progress"));
export const S040 = scenario("S040", "普通目录编辑告警与真实 Git 提交", "Cursor", "WebUI", nodeCase("tests/review-plain-folder-real.test.mjs", "."));
