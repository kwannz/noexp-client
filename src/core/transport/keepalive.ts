/**
 * 职责：序列化 HTTP 壳层命令载荷并测量字节数，防止浏览器页面卸载时超出 Fetch keepalive 64 KiB 上限。
 * 边界与依赖：仅依赖 `@/core/bindings` 的 `Command` 类型，供 `httpShell.ts` 与草稿持久化使用。
 * 核心不变量/约束：`KEEPALIVE_BODY_LIMIT_BYTES` 固定为 65536 字节（Fetch 标准在途上限）。
 */
import type { Command } from "@/core/bindings";

export const KEEPALIVE_BODY_LIMIT_BYTES = 64 * 1024;

export function commandBody(command: Command): string {
  return JSON.stringify(command);
}

export function commandBodyBytes(command: Command): number {
  return new TextEncoder().encode(commandBody(command)).length;
}
