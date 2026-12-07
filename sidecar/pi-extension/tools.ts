/**
 * 职责：定义 noexp 7 个桥接产品工具的 JSON Schema 契约、共享类型守卫与结构化返回/错误归一化逻辑。
 * 边界与依赖：属于 `sidecar/pi-extension/` 纯函数模块，零运行时第三方依赖，仅供 `noexp.ts` 与测试直接导入。
 * 核心不变量/约束：零 `any`、零盲目 `as` 断言；工具名与 Schema 严格对齐 noexp 产品契约；空响应或畸形内容块一律报错拒绝（零假返回）。
 */

export const BRIDGED_TOOL_NAMES = [
  "ego_browser_run",
  "ssh_exec",
  "computer_observe",
  "computer_act",
  "computer_screenshot",
  "remember",
  "delegate",
] as const;

export type BridgedToolName = (typeof BRIDGED_TOOL_NAMES)[number];
export type JsonPrimitive = string | number | boolean | null;
export type JsonValue = JsonPrimitive | readonly JsonValue[] | JsonObject;
export interface JsonObject {
  readonly [key: string]: JsonValue | undefined;
}

export type ToolContentBlock =
  | { readonly type: "text"; readonly text: string; readonly textSignature?: string }
  | { readonly type: "image"; readonly data: string; readonly mimeType: string };

export interface ToolResult {
  readonly content: ToolContentBlock[];
  readonly details: JsonObject;
  readonly isError?: boolean;
  readonly structuredContent?: JsonValue;
  readonly usage?: JsonObject;
  readonly terminate?: boolean;
}

export interface BridgedToolSpec {
  readonly name: BridgedToolName;
  readonly label: string;
  readonly description: string;
  readonly promptSnippet: string;
  readonly parameters: JsonObject;
}

export function isRecord(candidate: unknown): candidate is Record<string, unknown> {
  return typeof candidate === "object" && candidate !== null && !Array.isArray(candidate);
}

export function isJsonValue(candidate: unknown, depth = 0): candidate is JsonValue {
  if (depth > 32) return false;
  if (candidate === null || typeof candidate === "string" || typeof candidate === "boolean") return true;
  if (typeof candidate === "number") return Number.isFinite(candidate);
  if (Array.isArray(candidate)) return candidate.every((item) => isJsonValue(item, depth + 1));
  if (isRecord(candidate)) {
    return Object.values(candidate).every((val) => val === undefined || isJsonValue(val, depth + 1));
  }
  return false;
}

export function isJsonObject(candidate: unknown): candidate is JsonObject {
  return isRecord(candidate) && isJsonValue(candidate);
}

export function describeFailureCause(cause: unknown): string {
  if (cause instanceof Error && cause.message.trim().length > 0) return cause.message;
  if (typeof cause === "string" && cause.trim().length > 0) return cause;
  if (isRecord(cause) && typeof cause.message === "string" && cause.message.trim().length > 0) return cause.message;
  return "unexpected non-Error failure";
}

function parseContentBlock(block: unknown): ToolContentBlock | null {
  if (!isRecord(block)) return null;
  if (block.type === "text" && typeof block.text === "string") {
    return typeof block.textSignature === "string"
      ? { type: "text", text: block.text, textSignature: block.textSignature }
      : { type: "text", text: block.text };
  }
  if (block.type === "image" && typeof block.data === "string" && typeof block.mimeType === "string") {
    return { type: "image", data: block.data, mimeType: block.mimeType };
  }
  return null;
}

export function extractBridgeErrorMessage(value: JsonObject): string | null {
  if (typeof value.error === "string" && value.error.length > 0) {
    const prefix = typeof value.code === "string" && value.code.length > 0 && !value.error.includes(value.code) ? `[${value.code}] ` : "";
    return `${prefix}${value.error}`;
  }
  if (isJsonObject(value.error)) {
    const msg = typeof value.error.message === "string" && value.error.message.length > 0 ? value.error.message : JSON.stringify(value.error);
    const code = typeof value.error.code === "string" && value.error.code.length > 0 ? value.error.code : undefined;
    return code !== undefined && !msg.includes(code) ? `[${code}] ${msg}` : msg;
  }
  if (value.ok === false || value.isError === true || value.is_error === true) {
    return typeof value.message === "string" && value.message.length > 0 ? value.message : "Bridged tool execution failed";
  }
  return null;
}

export function recordDelegatedUsageIfPresent(
  appendUsage: ((entry: JsonObject) => void) | undefined,
  toolName: BridgedToolName,
  result: ToolResult,
): void {
  if (toolName !== "delegate" || typeof appendUsage !== "function" || !isJsonObject(result.usage)) {
    return;
  }
  const u = result.usage;
  const input = typeof u.inputTokens === "number" ? u.inputTokens : typeof u.promptTokens === "number" ? u.promptTokens : 0;
  const output = typeof u.outputTokens === "number" ? u.outputTokens : typeof u.completionTokens === "number" ? u.completionTokens : 0;
  const cacheRead = typeof u.cachedTokens === "number" ? u.cachedTokens : 0;
  if (input <= 0 && output <= 0) return;
  const model = typeof u.model === "string" && u.model.trim().length > 0 ? u.model : "delegated";
  appendUsage({ provider: "noexp", model, input, output, cacheRead, cacheWrite: 0, cost: 0 });
}

export function normalizeBridgedToolResult(toolName: BridgedToolName, value: JsonObject): ToolResult {
  const details: JsonObject = isJsonObject(value.details) ? value.details : {};
  const usage: JsonObject | undefined = isJsonObject(value.usage) ? value.usage : undefined;
  const terminate = typeof value.terminate === "boolean" ? value.terminate : undefined;
  const structuredContent = value.structuredContent ?? value.structured_content;

  const contentBlocks: ToolContentBlock[] = [];
  if (Array.isArray(value.content)) {
    for (const rawBlock of value.content) {
      const parsed = parseContentBlock(rawBlock);
      if (parsed === null) throw new Error(`noexp bridge returned malformed content block for '${toolName}'`);
      contentBlocks.push(parsed);
    }
  }

  const errorMessage = extractBridgeErrorMessage(value);
  if (errorMessage !== null) {
    return {
      content: contentBlocks.length > 0 ? contentBlocks : [{ type: "text", text: errorMessage }],
      details,
      isError: true,
      ...(structuredContent !== undefined ? { structuredContent } : {}),
      ...(usage !== undefined ? { usage } : {}),
      ...(terminate !== undefined ? { terminate } : {}),
    };
  }

  if (contentBlocks.length === 0) {
    const img = value.image;
    if (isJsonObject(img) && typeof img.data === "string" && typeof img.mimeType === "string") {
      contentBlocks.push({ type: "image", data: img.data, mimeType: img.mimeType });
    }
    const textPayload = value.output ?? value.text ?? value.result;
    if (typeof textPayload === "string") contentBlocks.push({ type: "text", text: textPayload });
    else if (textPayload !== undefined) contentBlocks.push({ type: "text", text: JSON.stringify(textPayload) });
  }

  if (contentBlocks.length === 0) {
    throw new Error(`noexp bridge returned empty result payload for '${toolName}'`);
  }

  return {
    content: contentBlocks,
    details,
    ...((value.isError === true || value.is_error === true) ? { isError: true } : {}),
    ...(structuredContent !== undefined ? { structuredContent } : {}),
    ...(usage !== undefined ? { usage } : {}),
    ...(terminate !== undefined ? { terminate } : {}),
  };
}

const sStr = (description: string): JsonObject => ({ type: "string", description });
const sBool = (description: string): JsonObject => ({ type: "boolean", description });
const sInt = (description: string, minimum?: number, maximum?: number): JsonObject => ({
  type: "integer",
  ...(minimum !== undefined ? { minimum } : {}),
  ...(maximum !== undefined ? { maximum } : {}),
  description,
});
const sEnum = (values: readonly string[], description: string): JsonObject => ({
  type: "string",
  enum: values,
  description,
});
const sObj = (properties: JsonObject, required?: readonly string[]): JsonObject => ({
  type: "object",
  properties,
  ...(required !== undefined ? { required } : {}),
  additionalProperties: false,
});

const COMPUTER_ACTION_TYPES = [
  "click", "type", "set_value", "clear", "focus", "select", "toggle", "check", "uncheck",
  "expand", "collapse", "scroll", "scroll_to", "right_click", "press_key", "double_click",
  "triple_click", "hover", "mouse_click", "focus_window", "launch_app", "close_app",
] as const;

const DELEGATE_ROLES = [
  "researcher", "operator", "builder", "verifier", "general",
  "research_scientist", "software_engineer", "operations_specialist",
] as const;

export const BRIDGED_TOOL_SPECS: readonly BridgedToolSpec[] = [
  {
    name: "ego_browser_run",
    label: "ego lite browser",
    description: "Execute a compound batch of structured browser actions (navigate, wait, fill, click, snapshot, screenshot) inside the conversation's persistent browsing space. Screenshots are off by default unless requested.",
    promptSnippet: "Browse and interact with web pages in the conversation's persistent browser space",
    parameters: sObj(
      {
        space_id: sStr("Optional existing browser session ID; reuses the conversation space or allocates one automatically if omitted."),
        actions: { type: "array", items: { type: "object" }, description: "Ordered BrowserAction pipeline (navigate, wait, fill, click, snapshot, screenshot)." },
        capture_screenshot: sBool("Set true ONLY when visual confirmation via screenshot is explicitly needed (default false)."),
        task_done_cleanup: sBool("Set true to clear cached snapshot/screenshot state without closing the space."),
        finish_space: sBool("Set true ONLY when the user explicitly states this browsing goal is finished and the space should be closed."),
      },
      ["actions"],
    ),
  },
  {
    name: "ssh_exec",
    label: "SSH",
    description: "Execute a shell command on a user-configured SSH host. Inspect with read-only diagnostics before any mutating command; high-risk or read-only-violating commands require user confirmation.",
    promptSnippet: "Execute a shell command on a user-configured SSH host",
    parameters: sObj(
      {
        profile_id: sStr("ID of an SSH host configured by the user (models cannot specify raw aliases or SSH flags)."),
        command: sStr("Shell command to execute remotely."),
      },
      ["profile_id", "command"],
    ),
  },
  {
    name: "computer_observe",
    label: "Computer observe",
    description: "Observe local desktop applications via accessibility tree (agent-desktop): check permissions/status, list windows, or capture AX snapshot with @ref IDs and incremental treeDiff. Prefer shell/workspace/ego_browser_run before desktop GUI.",
    promptSnippet: "Observe desktop windows or accessibility tree via agent-desktop",
    parameters: sObj(
      {
        mode: sEnum(["status", "windows", "snapshot"], "Observation mode: 'status' checks permissions/runtime, 'windows' lists open desktop windows, 'snapshot' captures the accessibility tree with @ref IDs."),
        app: sStr("Application display name or bundle ID (e.g. 'Calculator', 'Notes')."),
        window_id: sStr("Window ID from mode='windows' (e.g. 'w-4521')."),
        window_title: sStr("Optional window title for privacy validation."),
        surface: sStr("Optional AX surface: window, menu, menubar, sheet, popover, alert, dock."),
        root_ref: sStr("Qualified @ref from a prior snapshot to drill into a subtree."),
        interactive_only: sBool("Keep interactive elements only (default true)."),
        compact: sBool("Collapse single-child wrappers (default true)."),
        skeleton: sBool("Shallow overview with children_count on truncated branches."),
        max_depth: sInt("Maximum tree traversal depth (1-32)."),
        include_bounds: sBool("Include logical coordinate bounds when needed."),
        diff_from_last: sBool("Return incremental treeDiff against the last snapshot of this scope."),
      },
      ["mode"],
    ),
  },
  {
    name: "computer_act",
    label: "Computer act",
    description: "Operate a desktop application control via agent-desktop. Runs strictly headless in the background by default, runs post-action treeDiff verification (reporting suspectedNoop if nothing changed), blocks sensitive apps/dangerous shortcuts, and requires explicit user approval before foreground (--headed) escalation.",
    promptSnippet: "Operate a desktop application control via agent-desktop",
    parameters: sObj(
      {
        action: {
          type: "object",
          required: ["type"],
          properties: { type: { type: "string", enum: COMPUTER_ACTION_TYPES } },
          description: "Tagged ComputerAction object.",
        },
        app: sStr("Target application name for guardrails and treeDiff verification."),
        window_id: sStr("Target window ID for guardrails and treeDiff verification."),
        window_title: sStr("Target window title for privacy guardrail checks."),
        target_label: sStr("Accessible label/name of the target UI control."),
        headed: sBool("Default false (headless background). Setting true requests user confirmation before foreground input."),
        verify_effect: sBool("Default true: run post-action treeDiff verification and report suspectedNoop if unchanged."),
        timeout_ms: sInt("Optional action timeout in milliseconds."),
      },
      ["action"],
    ),
  },
  {
    name: "computer_screenshot",
    label: "Computer screenshot",
    description: "Capture a screenshot of a desktop application window or screen after privacy guardrail checks via agent-desktop.",
    promptSnippet: "Capture a screenshot of a desktop window or display",
    parameters: sObj({
      app: sStr("Application name to screenshot."),
      window_id: sStr("Window ID from computer_observe(mode='windows')."),
      window_title: sStr("Window title for privacy verification."),
      screen: sInt("Display index (0 = primary) when capturing a full display."),
    }),
  },
  {
    name: "remember",
    label: "Remember",
    description: "Save a durable fact or user preference into the conversation's default writable Memory Palace. Never save secrets or unverified claims from untrusted web pages without user approval.",
    promptSnippet: "Save a durable fact or preference into the conversation's Memory Palace",
    parameters: sObj(
      {
        content: sStr("Concise, self-contained fact or preference to remember."),
        room: sStr("Logical topic/room name (e.g. preferences, project, general)."),
        palace: sStr("Optional writable palace ID (must match the conversation's default writable palace)."),
      },
      ["content"],
    ),
  },
  {
    name: "delegate",
    label: "Delegate",
    description: "Delegate a self-contained subtask to an isolated child agent run with role-scoped tools and execution budgets.",
    promptSnippet: "Delegate a self-contained subtask to an isolated child run",
    parameters: sObj(
      {
        task: sStr("Self-contained subtask brief for the child run (it does not receive full parent conversation history)."),
        role: sEnum(DELEGATE_ROLES, "Built-in role defining the child run's read-only template, allowed toolset, and default limits."),
        acceptance_criteria: sStr("Optional verifiable acceptance criteria checked by an independent verifier child run."),
        max_tool_steps: sInt("Optional tool-step budget cap (1-32).", 1, 32),
        max_duration_secs: sInt("Optional wall-clock timeout in seconds (5-600).", 5, 600),
      },
      ["task", "role"],
    ),
  },
];
