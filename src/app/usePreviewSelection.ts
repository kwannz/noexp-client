import { useCallback, useEffect, useMemo, useState } from "react";
import type { ArtifactPreview } from "@/core/artifacts";
import type { Conversation } from "@/core/bindings";
import { extractPreviewableArtifacts } from "@/core/markdown";
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";

interface PreviewPin {
  root: string;
  owner: string;
  artifactId?: string;
  offloaded?: ArtifactPreview;
}

/** Newest explicit choice first, with one choice per actual conversation owner. */
export function usePreviewSelection(root: string | null, onError: (error: unknown) => void) {
  const [pins, setPins] = useState<PreviewPin[]>([]);
  const active = pins.find(pin => pin.root === root);
  const owner = active?.owner ?? root;
  const path = useChatStore(state => owner ? state.trees[owner]?.activePath : undefined);

  const choose = useCallback((artifact: ArtifactPreview) => {
    const owner = artifact.conversationId ?? root;
    if (!root || !owner) return;
    const chat = useChatStore.getState().trees[owner]?.conversation;
    if (owner !== root && chat?.parentConversationId !== root) return;
    const pin: PreviewPin = { root, owner, artifactId: artifact.id };
    // Offloaded artifacts, reply decks, reply narrations and the video studio are not fenced blocks of a
    // reply, so the pin keeps them.
    if (artifact.offloadRefId || artifact.wholeReply || artifact.localTool) pin.offloaded = artifact;
    setPins(previous => [pin, ...previous.filter(item => item.owner !== owner)]);

  }, [root]);

  const forget = useCallback((id: string) => {
    setPins(previous => previous.filter(pin => pin.root !== id && pin.owner !== id));
  }, []);

  const reconcile = useCallback((conversations: Conversation[]) => {
    const ids = new Set(conversations.map(chat => chat.id));
    setPins(previous => {
      const live = previous.filter(pin => ids.has(pin.root) && ids.has(pin.owner));
      return live.length === previous.length ? previous : live;
    });
  }, []);

  // Inactive trees are evicted. Reopen the owner's real tree before exposing its saved preview.
  useEffect(() => {
    if (!owner || owner === root || path) return;
    let current = true;
    void ipc.getConversationTree(owner).then(tree => {
      if (!current) return;
      if (tree.conversation.parentConversationId !== root) { forget(owner); return; }
      if (!useChatStore.getState().trees[owner]) useChatStore.getState().updateTree(tree, owner);
    }).catch(error => {
      if (current) { forget(owner); onError(error); }
    });
    return () => { current = false; };
  }, [owner, root, path, forget, onError]);

  const versions = useMemo(() => {
    const artifacts: ArtifactPreview[] = [];
    const offloaded = active?.offloaded;
    for (const message of path ?? []) {
      if (message.role === "assistant") {
        artifacts.push(...extractPreviewableArtifacts(message.content, message.id)
          .map(item => ({ ...item, conversationId: message.conversationId })));
        // A reply deck or narration takes its reply's place, so a later artifact is offered as the newer version.
        if (offloaded?.wholeReply && offloaded.messageId === message.id) artifacts.push(offloaded);
      }
    }
    if (path && offloaded && !offloaded.wholeReply && (!offloaded.messageId || path.some(node => node.id === offloaded.messageId))) {
      artifacts.push(offloaded);
    }
    return artifacts;
  }, [path, active?.offloaded]);
  const selected = versions.find(item => item.id === active?.artifactId);
  useEffect(() => {
    if (!active?.artifactId || !path || selected) return;
    // The branch no longer contains this message. Follow the same owner's active branch.
    setPins(previous => previous.map(pin => pin === active ? { root: pin.root, owner: pin.owner } : pin));
  }, [active, path, selected]);

  return { owner, versions, artifact: selected ?? versions[versions.length - 1] ?? null,
    autoOwner: selected || (active?.artifactId && !path) ? null : owner, choose, forget, reconcile };
}
