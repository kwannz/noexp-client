// CREAO-03: the composer's local commands. A command opens a surface of this app; a command at the
// start of the caret's line is not sent to the model (a `/word` on another line is sent as text). Its `run` is present only when the parent supplied that surface for this chat.
import { parseCompactCommand } from "@/core/compaction";
import type { TranslationKey } from "@/core/i18n";

export interface ComposerCommand {
  name: "/slide" | "/narrate" | "/video" | "/transcribe" | "/image" | "/workflow" | "/workflow run" | "/compact";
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
}

export function composerCommands({ onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage, onOpenWorkflows, onRunWorkflow }: ComposerCommandActions): ComposerCommand[] {
  return [
    { name: "/slide", description: "composer.commandSlides", run: onOpenSlides },
    { name: "/narrate", description: "composer.commandNarrate", run: onOpenNarration },
    { name: "/video", description: "composer.commandVideo", run: onOpenVideo },
    { name: "/transcribe", description: "composer.commandTranscribe", run: onOpenTranscription },
    { name: "/image", description: "composer.commandImage", run: onDraftImage },
    { name: "/workflow", description: "composer.commandWorkflow", run: onOpenWorkflows },
    { name: "/workflow run", description: "composer.commandWorkflowRun", run: onRunWorkflow },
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
  let command: ComposerCommand | null = null;
  for (const item of commands) {
    const fits = rest.startsWith(item.name) && (rest.length === item.name.length || /\s/.test(rest[item.name.length]))
      && (!item.sentWithDraft || item.sentWithDraft(text));
    if (fits && (!command || item.name.length > command.name.length)) command = item;
  }
  if (!command) return null;
  const commandEnd = start + indent.length + command.name.length;
  const end = /^[\t ]/.test(text.slice(commandEnd, commandEnd + 1)) ? commandEnd + 1 : commandEnd;
  return { command, remainingDraft: text.slice(0, start + indent.length) + text.slice(end) };
}
