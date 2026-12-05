// 职责：汇集十个分组的具名场景，提供唯一 S001..S100 注册表。
// 边界与依赖：只登记函数，不在导入时启动应用或访问真实用户环境。
// 核心不变量：排序后由入口验证连续编号，每项对应独立执行函数。
import * as G1 from "./groups/g01-auth-gtm.mjs";
import * as G2 from "./groups/g02-model-stream.mjs";
import * as G3 from "./groups/g03-context-composer.mjs";
import * as G4 from "./groups/g04-edit-history.mjs";
import * as G5 from "./groups/g05-agent-control.mjs";
import * as G6 from "./groups/g06-pty-ssh.mjs";
import * as G7 from "./groups/g07-browser-mcp.mjs";
import * as G8 from "./groups/g08-cli-rpc.mjs";
import * as G9 from "./groups/g09-product-workflows.mjs";
import * as G10 from "./groups/g10-security-release.mjs";
export const scenarios = [G1, G2, G3, G4, G5, G6, G7, G8, G9, G10].flatMap(Object.values).sort((a, b) => a.id.localeCompare(b.id));
