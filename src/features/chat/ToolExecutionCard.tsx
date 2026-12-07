/**
 * 职责：渲染 `pi` 风格可折叠工具调用卡片（支持流式实时更新、历史持久化工具记录、`edit` 差异视图、`codemode` 脚本与 `Ctrl+O` 全局展开/折叠）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/core/bindings`、`@/core/diff`、`@/ui/DiffView`、`@/ui/utils` 与 `./store`，零跨 feature 引用。
 * 核心不变量/约束：纯展示与本地折叠态，响应 `useChatStore.toolOutputsEpoch` 实现 `Ctrl+O` 全局同步且保留单卡独立切换能力。
 */
import { memo, useEffect, useMemo, useState } from "react";
import { ChevronDown, Code2, FileCode2, FileText, Search, Terminal, Wrench } from "lucide-react";
import type { PersistedToolCall } from "@/core/bindings";
import { parseWorkspaceDiff } from "@/core/diff";
import { logWarn } from "@/core/log";
import { DiffView } from "@/ui/DiffView";
import { cn } from "@/ui/utils";
import { useChatStore, type LiveToolExecutionItem } from "@/features/chat/store";

export interface NormalizedToolCardItem {
  id: string;
  toolName: string;
  status: "running" | "done" | "error";
  argumentsJson: string | null;
  output: string | null;
  exitCode: number | null;
  diff: string | null;
}

function safeParseArgs(raw: string | null): Record<string, unknown> | null {
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)) {
      return Object.fromEntries(Object.entries(parsed));
    }
  } catch (err) {
    logWarn("chat", "parse_tool_args_json_failed", err);
  }
  return null;
}

function summarizeArgs(toolName: string, args: Record<string, unknown> | null, rawArgs: string | null): string {
  if (!args) return rawArgs ? rawArgs.slice(0, 88) : "";
  const str = (key: string) => (typeof args[key] === "string" ? String(args[key]).trim() : "");
  if (toolName === "bash" || toolName === "ssh_exec") {
    const cmd = str("command");
    return cmd ? `$ ${cmd.split("\n")[0].slice(0, 96)}` : "";
  }
  if (toolName === "read" || toolName === "write" || toolName === "edit" || toolName === "ls") {
    return str("path") || str("file_path") || str("dir") || ".";
  }
  if (toolName === "grep" || toolName === "find" || toolName === "tool_search") {
    return str("pattern") || str("query") || str("glob") || str("path");
  }
  if (toolName === "codemode") {
    const code = str("code") || str("script");
    return code ? code.split("\n").find((line) => line.trim().length > 0)?.slice(0, 84) ?? "script" : "script";
  }
  for (const key of ["path", "command", "query", "url", "task", "pattern", "room"]) {
    const val = str(key);
    if (val) return val.slice(0, 88);
  }
  const first = Object.entries(args)[0];
  return first ? `${first[0]}=${String(first[1]).slice(0, 64)}` : "";
}

function synthesizeEditLines(args: Record<string, unknown> | null): string | null {
  if (!args) return null;
  const oldStr = typeof args.oldText === "string" ? args.oldText : typeof args.old_string === "string" ? args.old_string : null;
  const newStr = typeof args.newText === "string" ? args.newText : typeof args.new_string === "string" ? args.new_string : null;
  if (oldStr === null && newStr === null) return null;
  const lines: string[] = [];
  if (oldStr) {
    for (const line of oldStr.split("\n").slice(0, 40)) lines.push(`- ${line}`);
  }
  if (newStr) {
    for (const line of newStr.split("\n").slice(0, 40)) lines.push(`+ ${line}`);
  }
  return lines.join("\n");
}

function ToolIcon({ toolName }: { toolName: string }) {
  if (toolName === "bash" || toolName === "ssh_exec") return <Terminal className="h-3 w-3 shrink-0" strokeWidth={1.6} />;
  if (toolName === "edit" || toolName === "write") return <FileCode2 className="h-3 w-3 shrink-0" strokeWidth={1.6} />;
  if (toolName === "read" || toolName === "ls") return <FileText className="h-3 w-3 shrink-0" strokeWidth={1.6} />;
  if (toolName === "grep" || toolName === "find" || toolName === "tool_search") return <Search className="h-3 w-3 shrink-0" strokeWidth={1.6} />;
  if (toolName === "codemode") return <Code2 className="h-3 w-3 shrink-0" strokeWidth={1.6} />;
  return <Wrench className="h-3 w-3 shrink-0" strokeWidth={1.6} />;
}

export function fromLiveToolItem(item: LiveToolExecutionItem): NormalizedToolCardItem {
  return {
    id: item.toolCallId,
    toolName: item.toolName,
    status: item.status,
    argumentsJson: item.argumentsJson,
    output: item.output,
    exitCode: item.exitCode,
    diff: item.diff,
  };
}

export function fromPersistedToolCall(item: PersistedToolCall): NormalizedToolCardItem {
  return {
    id: item.callId,
    toolName: item.toolName,
    status: item.isError ? "error" : "done",
    argumentsJson: item.arguments || null,
    output: item.output ?? null,
    exitCode: null,
    diff: null,
  };
}

const ToolExecutionCard = memo(function ToolExecutionCard({ item }: { item: NormalizedToolCardItem }) {
  const globalExpanded = useChatStore((s) => s.toolOutputsExpanded);
  const globalEpoch = useChatStore((s) => s.toolOutputsEpoch);
  const [expanded, setExpanded] = useState(globalExpanded);

  useEffect(() => {
    setExpanded(globalExpanded);
  }, [globalExpanded, globalEpoch]);

  const parsedArgs = useMemo(() => safeParseArgs(item.argumentsJson), [item.argumentsJson]);
  const summary = useMemo(() => summarizeArgs(item.toolName, parsedArgs, item.argumentsJson), [item.toolName, parsedArgs, item.argumentsJson]);
  const parsedDiff = useMemo(() => {
    if (!expanded || item.toolName !== "edit" || !item.diff) return null;
    try {
      const parsed = parseWorkspaceDiff(item.diff);
      return parsed.files.length > 0 ? parsed.files : null;
    } catch (err) {
      logWarn("chat", "parse_tool_diff_failed", err);
      return null;
    }
  }, [expanded, item.toolName, item.diff]);

  const fallbackEditPatch = useMemo(
    () => (expanded && item.toolName === "edit" && !parsedDiff ? (item.diff ?? synthesizeEditLines(parsedArgs)) : null),
    [expanded, item.toolName, parsedDiff, item.diff, parsedArgs],
  );
  const codemodeScript = useMemo(() => {
    if (!expanded || item.toolName !== "codemode" || !parsedArgs) return null;
    const raw = typeof parsedArgs.code === "string" ? parsedArgs.code : typeof parsedArgs.script === "string" ? parsedArgs.script : null;
    return raw && raw.trim().length > 0 ? raw : null;
  }, [expanded, item.toolName, parsedArgs]);

  return (
    <div
      data-testid={`tool-card-${item.toolName}`}
      data-tool-status={item.status}
      className={cn(
        "rounded-[6px] border overflow-hidden text-[12px] transition-colors",
        item.status === "error"
          ? "border-accent-danger/40 bg-accent-danger/[0.04]"
          : "border-hairline bg-surface",
      )}
    >
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 text-left hover:bg-subtle transition-colors"
      >
        <div className="flex items-center gap-2 min-w-0 flex-1">
          <span
            className={cn(
              "h-1.5 w-1.5 rounded-full shrink-0",
              item.status === "running"
                ? "bg-accent-warm animate-breath-glow"
                : item.status === "error"
                  ? "bg-accent-danger"
                  : "bg-accent-sage",
            )}
          />
          <span className="inline-flex items-center gap-1 font-mono text-[11px] font-medium text-ink-primary shrink-0">
            <ToolIcon toolName={item.toolName} />
            <span>{item.toolName}</span>
          </span>
          {summary && (
            <span className="truncate font-mono text-[11px] text-ink-muted" title={summary}>
              {summary}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          {typeof item.exitCode === "number" && (
            <span
              className={cn(
                "rounded px-1.5 py-0.5 font-mono text-[10px] tabular-nums",
                item.exitCode === 0
                  ? "bg-subtle text-ink-muted"
                  : "bg-accent-danger/15 text-accent-danger",
              )}
            >
              exit {item.exitCode}
            </span>
          )}
          <ChevronDown className={cn("h-3.5 w-3.5 text-ink-muted transition-transform duration-base", expanded && "rotate-180")} />
        </div>
      </button>

      {expanded && (
        <div className="border-t border-hairline px-3 py-2 space-y-2 bg-canvas/55">
          {codemodeScript && (
            <pre className="max-h-52 overflow-auto rounded bg-surface border border-hairline p-2 font-mono text-[11.5px] leading-relaxed text-ink-primary whitespace-pre-wrap">
              <code>{codemodeScript}</code>
            </pre>
          )}
          {parsedDiff ? (
            <div className="max-h-72 overflow-auto rounded border border-hairline">
              <DiffView files={parsedDiff} />
            </div>
          ) : fallbackEditPatch ? (
            <pre className="max-h-60 overflow-auto rounded bg-surface border border-hairline p-2 font-mono text-[11.5px] leading-relaxed whitespace-pre-wrap">
              {fallbackEditPatch.split("\n").map((line, i) => (
                <span
                  key={i}
                  className={cn(
                    "block",
                    line.startsWith("+") ? "text-accent-sage" : line.startsWith("-") ? "text-accent-danger" : "text-ink-secondary",
                  )}
                >
                  {line}
                </span>
              ))}
            </pre>
          ) : item.argumentsJson && !codemodeScript && (
            <pre className="max-h-36 overflow-auto rounded bg-surface border border-hairline p-2 font-mono text-[11px] leading-relaxed text-ink-muted whitespace-pre-wrap break-all">
              {item.argumentsJson}
            </pre>
          )}
          {item.output !== null && item.output.length > 0 && (
            <pre
              data-testid="tool-card-output"
              className={cn(
                "max-h-64 overflow-auto rounded border p-2 font-mono text-[11.5px] leading-relaxed whitespace-pre-wrap break-words",
                item.status === "error"
                  ? "border-accent-danger/35 bg-accent-danger/[0.06] text-accent-danger"
                  : "border-hairline bg-surface text-ink-secondary",
              )}
            >
              {item.output}
            </pre>
          )}
        </div>
      )}
    </div>
  );
});

export const ToolExecutionList = memo(function ToolExecutionList({ items }: { items: readonly NormalizedToolCardItem[] }) {
  if (items.length === 0) return null;
  return (
    <div data-testid="tool-execution-list" className="mb-2.5 space-y-1.5">
      {items.map((item) => (
        <ToolExecutionCard key={item.id} item={item} />
      ))}
    </div>
  );
});
