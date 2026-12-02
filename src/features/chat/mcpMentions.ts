// CREAO-06: the tools of enabled local MCP plugins, offered in the composer's @ menu under the name
// the model calls them by, so a draft can point the model at one tool.
import { useCallback, useEffect, useRef, useState } from "react";
import type { ListedPlugin } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

export interface McpMentionTool {
  /** The name the next run gives the model (`plugin__<plugin>__<tool>`); written into the draft. */
  modelName: string;
  toolName: string;
  pluginName: string;
  /** The plugin's own description of the tool, shown as text only. */
  description: string;
}

/** The enabled tools of every listed plugin, in list order. */
export function mcpMentionTools(plugins: ListedPlugin[]): McpMentionTool[] {
  return plugins.flatMap((plugin) =>
    plugin.enabledTools.map((tool) => ({
      modelName: tool.modelName,
      toolName: tool.toolName,
      pluginName: plugin.manifest.name || plugin.manifest.id,
      description: plugin.tools.find((info) => info.name.trim() === tool.toolName)?.description.trim() ?? "",
    })),
  );
}

export interface McpMentionState {
  tools: McpMentionTool[];
  loading: boolean;
  /** The raw failure of the last load, shown through `describeAppError`. */
  error: unknown;
  retry: () => void;
}

/** Reads the plugin list each time the @ menu opens, so a plugin enabled meanwhile is offered. */
export function useMcpMentionTools(open: boolean): McpMentionState {
  const [tools, setTools] = useState<McpMentionTool[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const request = useRef(0);

  const load = useCallback(() => {
    const id = ++request.current;
    setLoading(true);
    setError(null);
    ipc.listPlugins().then(
      (plugins) => {
        if (id !== request.current) return;
        setTools(mcpMentionTools(plugins));
        setLoading(false);
      },
      (err: unknown) => {
        if (id !== request.current) return;
        logWarn("chat", "mcp_mention_tools_failed", err);
        setTools([]);
        setError(err);
        setLoading(false);
      },
    );
  }, []);

  useEffect(() => {
    if (open) load();
    // A menu that closes drops any answer still on its way.
    else request.current += 1;
  }, [open, load]);

  return { tools, loading, error, retry: load };
}
