export interface ArtifactPreview {
  id: string;
  title: string;
  language: string;
  code: string;
  messageId?: string;
  offloadRefId?: string;
  conversationId?: string;
  /** A whole assistant reply opened as a slide deck (CREAO-05), not a fenced block inside it. */
  wholeReply?: boolean;
}
