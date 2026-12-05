/**
 * 职责：加载真实工作区索引并为输入框提供即时模糊补全。
 * 边界与依赖：仅依赖共享契约、传输层与本模块菜单类型；不扫描浏览器本机文件。
 * 核心不变量：会话或绑定目录切换立即丢弃旧索引与请求；错误与扫描截断可见。
 */
import { useCallback, useEffect, useRef, useState } from "react";
import type { MentionTarget, WorkspaceMentionIndex } from "@/core/bindings";
import type { TranslateFn } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import type { MentionItem } from "./AtMentionMenu";

export function fuzzyScore(query: string, label: string): number | null {
  const needle = [...query.toLocaleLowerCase()];
  const haystack = [...label.toLocaleLowerCase()];
  let at = 0;
  let score = 0;
  let previous = -1;
  for (const char of needle) {
    const found = haystack.indexOf(char, at);
    if (found < 0) return null;
    score += found === previous + 1 ? 0 : found - at + 4;
    previous = found;
    at = found + 1;
  }
  return score + haystack.length / 1000;
}

export function workspaceMentionItems(targets: MentionTarget[], query: string, t: TranslateFn): MentionItem[] {
  const prefix = /^(file|folder):/.exec(query.toLowerCase());
  const needle = prefix ? query.slice(prefix[0].length) : query;
  const matches: Array<{ item: MentionItem; score: number }> = [];
  for (const target of [{ kind: "diff" } satisfies MentionTarget, ...targets]) {
    if (target.kind !== "file" && target.kind !== "folder" && target.kind !== "diff") continue;
    if (prefix && target.kind !== prefix[1]) continue;
    const label = target.kind === "diff" ? "@diff / @git" : target.path;
    const score = fuzzyScore(needle, label);
    if (score === null) continue;
    matches.push({ score, item: {
      id: `workspace:${target.kind}:${label}`, group: "files", kind: target.kind, label,
      subtitle: t(`composer.mentionKind.${target.kind}`), badge: t("composer.mentionGroup.files"), target,
    } });
  }
  return matches.sort((a, b) => a.score - b.score || a.item.label.localeCompare(b.item.label)).slice(0, 40).map(({ item }) => item);
}

export function useWorkspaceMentions(conversationId: string | null, workspaceFolder: string | null, open: boolean) {
  const owner = JSON.stringify([conversationId, workspaceFolder]);
  const currentOwner = useRef(owner);
  currentOwner.current = owner;
  const [index, setIndex] = useState<{ owner: string; value: WorkspaceMentionIndex }>({
    owner, value: { targets: [], truncated: false },
  });
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const request = useRef(0);
  const load = useCallback(() => {
    const id = ++request.current;
    setError(null);
    if (!conversationId || !workspaceFolder) {
      setIndex({ owner, value: { targets: [], truncated: false } });
      setLoading(false);
      return;
    }
    setLoading(true);
    const isCurrent = () => id === request.current && currentOwner.current === owner;
    ipc.listWorkspaceMentions(conversationId).then((value) => {
      if (!isCurrent()) return;
      setIndex({ owner, value });
      setLoading(false);
    }, (err: unknown) => {
      if (!isCurrent()) return;
      logWarn("chat", "workspace_mentions_failed", err);
      setError(err);
      setLoading(false);
    });
  }, [conversationId, workspaceFolder, owner]);
  useEffect(() => {
    setIndex({ owner, value: { targets: [], truncated: false } });
    load();
    return () => { request.current += 1; };
  }, [load, owner]);
  useEffect(() => { if (open) load(); }, [open, load]);
  const current = index.owner === owner;
  return {
    ...(current ? index.value : { targets: [], truncated: false }),
    loading: current ? loading : Boolean(conversationId && workspaceFolder),
    error: current ? error : null,
    retry: load,
  };
}
