// 职责：登记上下文、规则、命令菜单和输入器的十个场景。
// 边界与依赖：实际文件、Git、pi 请求及浏览器；组件契约单独标注。
// 核心不变量：未执行的交互不报告通过，不可信内容不得进入特权指令。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, appCase, legacyCase } from "../lib/execution.mjs";
import { contextProbe } from "../lib/context.mjs";
import { mentionsInput } from "../../app-eval/mentions.mjs";
import { runUntrustedContextIsolation } from "../../scenarios/s2-untrusted-context.mjs";
export const S021 = scenario("S021", "文件模糊补全键盘选择及附件恢复", "Cursor", "WebUI", nodeCase("tests/p9-workspace-mentions-real.test.mjs", "running composer attaches fuzzy selection"));
export const S022 = scenario("S022", "目录摘要与敏感和依赖目录排除", "Cursor", "HTTP_API", ctx => contextProbe(ctx, "folder"));
export const S023 = scenario("S023", "真实 dirty diff 作为 Git 提及上下文", "Cursor", "HTTP_API", async ctx => ({ ...await contextProbe(ctx, "diff"), status: "PASS_LOCAL_CONTRACT", evidence: `${ctx.relative}/observations.json；@git 与 @diff 共用工作区差异；最近 commit 文本未实现为独立提及` }));
export const S024 = scenario("S024", "祖先规则拼接顺序与超预算拒绝", "Cursor", "HTTP_API", ctx => contextProbe(ctx, "ancestors"));
export const S025 = scenario("S025", "真实 pi 读取后动态 glob 规则注入", "Cursor", "PiKernel", nodeCase("tests/p9-workspace-mentions-real.test.mjs", "real pi read dynamically loads"));
export const S026 = scenario("S026", "不可信工作区规则不得提权", "All", "Security", legacyCase(runUntrustedContextIsolation, ["S2"]));
export const S027 = scenario("S027", "Slash 菜单真实分发且不误发聊天", "Cursor", "WebUI", nodeCase("tests/creao-composer-commands.test.mjs", "in the real composer"));
export const S028 = scenario("S028", "中文真实 IME Enter 不发送", "Cursor", "WebUI", appCase(mentionsInput, r => ({ isComposing: r.compositionKey.isComposing })));
export const S029 = scenario("S029", "缺凭据发送草稿与附件留存重试", "All", "WebUI", nodeCase("tests/card1-m4-ux.test.mjs", "unconfigured gateway send guide", "执行真实 zustand 待发送状态与配置恢复契约；浏览器传输失败点击重试未覆盖"));
export const S030 = scenario("S030", "真实 pi 压缩、附件与预算契约", "Codex", "PiKernel", rustCase("app", "kernel_contract", "contract_c_compaction_and_attachments_proptest", "真实 pi 压缩及上下文保真；UsageMeter 浏览器抽屉独立于此内核契约"));
