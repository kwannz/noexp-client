// 职责：登记上下文、规则、命令菜单和输入器的十个场景。
// 边界与依赖：实际文件、Git、pi 请求及浏览器；组件契约单独标注。
// 核心不变量：未执行的交互不报告通过，不可信内容不得进入特权指令。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, appCase, legacyCase, sequence } from "../lib/execution.mjs";
import { contextProbe } from "../lib/context.mjs";
import { failedSendRetry } from "../lib/composer.mjs";
import { compactUi } from "../lib/compaction.mjs";
import { mentionsInput } from "../../app-eval/mentions.mjs";
import { runUntrustedContextIsolation } from "../../scenarios/s2-untrusted-context.mjs";
export const S021 = scenario("S021", "文件模糊补全键盘选择及附件恢复", "Cursor", "WebUI", nodeCase("tests/p9-workspace-mentions-real.test.mjs", "running composer attaches fuzzy selection"));
export const S022 = scenario("S022", "目录摘要与敏感和依赖目录排除", "Cursor", "HTTP_API", ctx => contextProbe(ctx, "folder"));
export const S023 = scenario("S023", "Git 提及包含真实 HEAD 提交与 dirty diff", "Cursor", "HTTP_API", ctx => contextProbe(ctx, "diff"));
export const S024 = scenario("S024", "祖先规则拼接顺序与超预算拒绝", "Cursor", "HTTP_API", ctx => contextProbe(ctx, "ancestors"));
export const S025 = scenario("S025", "真实 pi 读取后动态 glob 规则注入", "Cursor", "PiKernel", nodeCase("tests/p9-workspace-mentions-real.test.mjs", "real pi read dynamically loads"));
export const S026 = scenario("S026", "不可信工作区规则不得提权", "All", "Security", legacyCase(runUntrustedContextIsolation, ["S2"]));
export const S027 = scenario("S027", "Slash 菜单真实分发且不误发聊天", "Cursor", "WebUI", nodeCase("tests/creao-composer-commands.test.mjs", "in the real composer", "实际 Chromium 执行生产 Composer 的菜单与回调契约；后端 undo/redo/compact 分别由 S036/S037/S030 实测"));
export const S028 = scenario("S028", "中文真实 IME Enter 不发送", "Cursor", "WebUI", appCase(mentionsInput, r => ({ isComposing: r.compositionKey.isComposing })));
export const S029 = scenario("S029", "发送断连保留草稿附件并真实重试", "All", "WebUI", failedSendRetry);
export const S030 = scenario("S030", "Composer 压缩、用量仪表与预算抽屉", "Codex", "PiKernel", sequence(compactUi, rustCase("app", "kernel_contract", "contract_c_compaction_and_attachments_proptest")));
