/**
 * 职责：从真实 pi 上下文收集文件目标，供 Rust 按路径动态加载工作区规则。
 * 边界与依赖：纯数据处理；不读取文件，不持有凭据，结果只经现有 stdio 桥发送。
 * 核心不变量：只接受已知文件工具的字符串路径；最终路径和读取权限由 Rust 校验。
 */
function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function contextFilePaths(messages: readonly unknown[]): string[] {
  const paths = new Set<string>();
  for (const message of messages) {
    if (!record(message)) continue;
    if (message.role === "user") {
      const parts = typeof message.content === "string" ? [message.content] : Array.isArray(message.content) ? message.content : [];
      for (const part of parts) {
        const text = typeof part === "string" ? part : record(part) && typeof part.text === "string" ? part.text : "";
        for (const match of text.matchAll(/^- file: (.+?) \([^,\n]+, [^)\n]+\)$/gm)) {
          if (!match[1].endsWith("/")) paths.add(match[1]);
        }
      }
    }
    if (message.role !== "assistant" || !Array.isArray(message.content)) continue;
    for (const block of message.content) {
      if (!record(block) || block.type !== "toolCall" || !["read", "edit", "write"].includes(String(block.name))) continue;
      const args = block.arguments;
      if (!record(args)) continue;
      const path = args.path ?? args.file_path;
      if (typeof path === "string" && path.length > 0) paths.add(path);
    }
  }
  return [...paths];
}
