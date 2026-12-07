/**
 * 职责：统一输入框菜单与实际发送路径的本地命令定义。
 * 边界与依赖：仅依赖公共解析器和翻译类型；界面入口由应用层注入。
 * 核心不变量：菜单只提供实际可执行的命令；控制命令保留到发送并交给内核。
 */
import type { PermissionMode } from "@/core/bindings";
import { parseCompactCommand } from "@/core/compaction";
import { parseHistoryCommand } from "@/core/historyCommands";
import type { TranslationKey } from "@/core/i18n";

export interface ComposerCommand {
  name: "/slide" | "/narrate" | "/video" | "/transcribe" | "/image" | "/workflow" | "/workflow run" | "/compact" | "/undo" | "/redo";
  aliases?: readonly string[];
  description: TranslationKey;
  run?: () => void;
  /**
   * CTX-UX-01: the command stays in the draft and is carried out when the draft is sent, with the
   * rest of the draft as its argument (`/compact [instructions]`). It is the send path's own test
   * of a whole draft (`parseCompactCommand`), so the menu offers it, and Enter keeps it in the
   * draft, only where sending carries it out (CREAO-INT-02); anywhere else it is ordinary text.
   */
  sentWithDraft?: (draft: string) => boolean;
}

export interface ComposerCommandActions {
  onOpenSlides?: () => void;
  onOpenNarration?: () => void;
  /** CREAO-08: Preview's local video studio for this conversation. */
  onOpenVideo?: () => void;
  /** CREAO-15: Preview's offline transcription tool for this conversation. */
  onOpenTranscription?: () => void;
  /** CREAO-13: adds the request for SVG artwork to this chat's draft; Preview exports the reply's SVG as a PNG. */
  onDraftImage?: () => void;
  onOpenWorkflows?: () => void;
  /** CREAO-12: runs this chat's approved plan (or opens Workflows to approve one). */
  onRunWorkflow?: () => void;
  /** Whether the current chat is a multi-bot group room (hides `/undo` and `/redo`). */
  isGroup?: boolean;
  /** Bound workspace folder (required for `/undo` and `/redo`; omitted in legacy callers defaults to allowed). */
  workspaceFolder?: string | null;
  /** Active permission mode (`plan` hides `/undo` and `/redo`). */
  permissionMode?: PermissionMode;
}

export function composerCommands({
  onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage, onOpenWorkflows, onRunWorkflow,
  isGroup = false, workspaceFolder, permissionMode,
}: ComposerCommandActions): ComposerCommand[] {
  const historyAvailable = !isGroup && (workspaceFolder === undefined || Boolean(workspaceFolder)) && permissionMode !== "plan";
  return [
    { name: "/slide", aliases: ["/slides"], description: "composer.commandSlides", run: onOpenSlides },
    { name: "/narrate", description: "composer.commandNarrate", run: onOpenNarration },
    { name: "/video", description: "composer.commandVideo", run: onOpenVideo },
    { name: "/transcribe", description: "composer.commandTranscribe", run: onOpenTranscription },
    { name: "/image", description: "composer.commandImage", run: onDraftImage },
    { name: "/workflow", description: "composer.commandWorkflow", run: onOpenWorkflows },
    { name: "/workflow run", description: "composer.commandWorkflowRun", run: onRunWorkflow },
    { name: "/undo", description: "composer.commandUndo", sentWithDraft: historyAvailable ? (draft) => parseHistoryCommand(draft) === "undo" : undefined },
    { name: "/redo", description: "composer.commandRedo", sentWithDraft: historyAvailable ? (draft) => parseHistoryCommand(draft) === "redo" : undefined },
    { name: "/compact", description: "composer.commandCompact", sentWithDraft: (draft) => parseCompactCommand(draft) !== null },
  ];
}

/**
 * The command at the start of the caret's line (after indentation), and the draft without it and one
 * following space. A command may have two words (`/workflow run`); the longest name that ends at a
 * space or the line's end wins. Typing, pasting and the Send button all go through this one lookup.
 */
export function findDraftCommand(text: string, commands: readonly ComposerCommand[], caret = text.length) {
  const start = text.lastIndexOf("\n", Math.max(0, caret - 1)) + 1;
  const newline = text.indexOf("\n", caret);
  const line = text.slice(start, newline === -1 ? text.length : newline);
  const indent = /^[\t ]*/.exec(line)?.[0] ?? "";
  const rest = line.slice(indent.length).toLowerCase();
  let matched: { command: ComposerCommand; tokenLength: number } | null = null;
  for (const item of commands) {
    if (item.sentWithDraft && !item.sentWithDraft(text)) continue;
    const forms = item.aliases ? [item.name, ...item.aliases] : [item.name];
    for (const form of forms) {
      const fits = rest.startsWith(form) && (rest.length === form.length || /\s/.test(rest[form.length]));
      if (fits && (!matched || form.length > matched.tokenLength)) {
        matched = { command: item, tokenLength: form.length };
      }
    }
  }
  if (!matched) return null;
  const commandEnd = start + indent.length + matched.tokenLength;
  const end = /^[\t ]/.test(text.slice(commandEnd, commandEnd + 1)) ? commandEnd + 1 : commandEnd;
  return { command: matched.command, remainingDraft: text.slice(0, start + indent.length) + text.slice(end) };
}
