// 职责：登记认证、账户和首次引导十个独立场景。
// 边界与依赖：真实浏览器与文件凭据，外部账户通过环回协议测试。
// 核心不变量：支付与桌面验收边界显式说明，凭据不进入报告。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, appCase, sequence } from "../lib/execution.mjs";
import { signedOut, oauth, balance, focusBalance, topUp } from "../lib/account.mjs";
import { recipeRoundTrip } from "../../app-eval/recipes.mjs";
import { gatewayErrorMatrix, signedOutAccountError } from "../lib/gateway-errors.mjs";
export const S001 = scenario("S001", "首启未登录 Hero 与双视口", "CREAO.ai", "WebUI", signedOut);
export const S002 = scenario("S002", "OAuth PKCE、复制、取消与重新登录", "CREAO.ai", "WebUI", oauth);
export const S003 = scenario("S003", "0600 凭据文件并发原子写入", "All", "Security", rustCase("store", "no_keychain", "independent_file_writers_preserve_every_committed_generation", "真实文件跨进程写入；未读取用户钥匙串清单，OS 弹窗审计未测"));
export const S004 = scenario("S004", "实时余额、账户分组与低余额阈值", "CREAO.ai", "WebUI", balance);
export const S005 = scenario("S005", "充值链接与五美元网关边界", "CREAO.ai", "WebUI", topUp);
export const S006 = scenario("S006", "十个网关错误码 CTA 与账户登录恢复", "CREAO.ai", "WebUI", sequence(gatewayErrorMatrix, signedOutAccountError, nodeCase("tests/gtm-and-streaming-real.test.mjs", "GTM-E2E-CLOSED-LOOP")));
export const S007 = scenario("S007", "回焦防抖更新账户余额", "CREAO.ai", "WebUI", focusBalance);
export const S008 = scenario("S008", "手动密钥保存及三语脱敏回显", "All", "HTTP_API", nodeCase("tests/terra-credentials-real.test.mjs", "settings describes a real file-backed", "正式构建锁定 NOEXP 来源，自定义 Base URL 不开放；本项验证实际文件存储与脱敏契约"));
export const S009 = scenario("S009", "Recipe 下载导入往返与脱敏", "CREAO.ai", "WebUI", appCase(recipeRoundTrip));
export const S010 = scenario("S010", "Web 能力就绪条与桌面边界", "All", "WebUI", nodeCase("tests/web-readiness-real.test.mjs", "APP-QA-WEB-READINESS-01"));
