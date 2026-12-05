/**
 * 职责：从真实 pi 上下文收集文件目标，供 Rust 按路径动态加载工作区规则。
 * 边界与依赖：纯数据处理；不读取文件，不持有凭据，结果只经现有 stdio 桥发送，规则附到实际文件来源消息。
 * 核心不变量：文件工具必须有同 ID、同工具名的成功结果；路径权限由 Rust 校验，工作区规则绝不升级为系统消息。
 */
function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function contextSources(messages: readonly unknown[]): { paths: string[]; sourceIndex: number | null } {
  const paths = new Set<string>();
  let sourceIndex: number | null = null;
  const pending = new Map<string, { name: string; path: string }>();
  for (const [index, message] of messages.entries()) {
    if (!record(message)) continue;
    if (message.role === "user") {
      const parts = typeof message.content === "string" ? [message.content] : Array.isArray(message.content) ? message.content : [];
      for (const part of parts) {
        const text = typeof part === "string" ? part : record(part) && typeof part.text === "string" ? part.text : "";
        for (const match of text.matchAll(/^- file: (.+?) \([^,\n]+, [^)\n]+\)$/gm)) {
          if (!match[1].endsWith("/")) {
            paths.add(match[1]);
            sourceIndex = index;
          }
        }
      }
    }
    if (message.role === "toolResult" && typeof message.toolCallId === "string") {
      const call = pending.get(message.toolCallId);
      pending.delete(message.toolCallId);
      if (call && message.isError === false && message.toolName === call.name) {
        paths.add(call.path);
        sourceIndex = index;
      }
    }
    if (message.role !== "assistant" || !Array.isArray(message.content)) continue;
    for (const block of message.content) {
      if (!record(block) || block.type !== "toolCall" || typeof block.id !== "string") continue;
      const name = block.name;
      if (name !== "read" && name !== "edit" && name !== "write") continue;
      const args = block.arguments;
      if (!record(args)) continue;
      const path = args.path ?? args.file_path;
      if (typeof path === "string" && path.length > 0) pending.set(block.id, { name, path });
    }
  }
  return { paths: [...paths], sourceIndex };
}

export function contextFilePaths(messages: readonly unknown[]): string[] {
  return contextSources(messages).paths;
}

export function appendWorkspaceInstructions(messages: readonly unknown[], instructions: string): readonly unknown[] {
  const { sourceIndex } = contextSources(messages);
  const source = sourceIndex === null ? undefined : messages[sourceIndex];
  if (!record(source)) throw new Error("Workspace instructions require an explicit file context source");
  const content = typeof source.content === "string"
    ? [{ type: "text", text: source.content }]
    : Array.isArray(source.content) ? source.content : [];
  return messages.map((message, index) => index === sourceIndex
    ? { ...source, content: [...content, { type: "text", text: instructions }] }
    : message);
}
