export interface ArtifactPreview {
  id: string;
  title: string;
  language: string;
  code: string;
  messageId?: string;
  offloadRefId?: string;
  conversationId?: string;
  /**
   * A whole assistant reply opened in a Preview tool (slide deck CREAO-05, narration CREAO-09), not a
   * fenced block inside it.
   */
  wholeReply?: boolean;
  /**
   * A Preview tool that edits files from this device for a conversation and belongs to no message
   * (the local video studio, CREAO-08). Preview keeps it pinned like an offloaded artifact.
   */
  localTool?: boolean;
}
