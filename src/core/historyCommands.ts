/**
 * 职责：识别输入框独立的撤销和重做命令。
 * 边界与依赖：纯文本解析，由菜单与应用发送入口共同使用。
 * 核心不变量：带正文、参数或嵌入其他行的斜杠文字不触发历史修改。
 */
export function parseHistoryCommand(text: string): "undo" | "redo" | null {
  switch (text.trim()) {
    case "/undo": return "undo";
    case "/redo": return "redo";
    default: return null;
  }
}
