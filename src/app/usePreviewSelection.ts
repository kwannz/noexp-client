import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ArtifactPreview } from "@/core/artifacts";
import type { Conversation } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { readTabValue, writeTabValue } from "@/core/tabStorage";
import { extractPreviewableArtifacts } from "@/core/markdown";
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";
import { openTool } from "@/app/toolRegistry";
import { useShowToast } from "@/app/shellStore";

interface PreviewPin {
  root: string;
  owner: string;
  artifactId?: string;
  offloaded?: ArtifactPreview;
}

/**
 * CREAO-11: this tab's Preview choices and whether Preview was open, so a reload of the same tab shows
 * the same items. Session storage keeps it for this tab only.
 */
const TAB_KEY = "noexp-tab-preview";
interface TabPreview { pins: PreviewPin[]; open: boolean }

const isText = (value: unknown): value is string => typeof value === "string";
function isPin(value: unknown): value is PreviewPin {
  const pin = value as PreviewPin | null;
  if (!pin || !isText(pin.root) || !isText(pin.owner)) return false;
  if (pin.artifactId !== undefined && !isText(pin.artifactId)) return false;
  const item = pin.offloaded;
  return item === undefined || (isText(item.id) && isText(item.title) && isText(item.language) && isText(item.code));
}

function restoredTab(): TabPreview {
  const saved = readTabValue<Partial<TabPreview>>(TAB_KEY);
  return { pins: Array.isArray(saved?.pins) ? saved.pins.filter(isPin) : [], open: saved?.open === true };
}

const isStudio = (pin: PreviewPin) => pin.offloaded?.localTool === true && pin.offloaded.language === "video";

/** Newest explicit choice first, with one choice per actual conversation owner. */
export function usePreviewSelection(root: string | null, onError: (error: unknown) => void) {
  const { t } = useI18n();
  const showToast = useShowToast();
  const [restored] = useState(restoredTab);
  const [pins, setPins] = useState<PreviewPin[]>(restored.pins);
  // CREAO-08: conversations whose local video studio was opened. Each keeps its studio mounted until the
  // conversation is gone, so its images survive moving between Preview items and conversations.
  // A studio restored after a reload starts without images: they were files in the page's memory.
  const [studios, setStudios] = useState<string[]>(() => restored.pins.filter(isStudio).map(pin => pin.owner));
  const previewOpen = useLayoutStore(state => state.splitOpen && state.splitTab === "preview");
  useEffect(() => {
    if (!restored.open) return;
    openTool("preview");
  }, [restored]);
  const memoryFailed = useRef(false);
  useEffect(() => {
    const value = pins.length || previewOpen ? { pins, open: previewOpen } : null;
    if (writeTabValue(TAB_KEY, value) || memoryFailed.current) return;
    memoryFailed.current = true;
    showToast(t("app.tabMemoryFailed"));
  }, [pins, previewOpen, showToast, t]);
  const rootRef = useRef(root);
  rootRef.current = root;
  const active = pins.find(pin => pin.root === root);
  const owner = active?.owner ?? root;
  const path = useChatStore(state => owner ? state.trees[owner]?.activePath : undefined);

  const choose = useCallback((artifact: ArtifactPreview) => {
    const effectiveRoot = rootRef.current ?? artifact.conversationId ?? null;
    const owner = artifact.conversationId ?? effectiveRoot;
    if (!effectiveRoot || !owner) return;
    const chat = useChatStore.getState().trees[owner]?.conversation;
    if (owner !== effectiveRoot && chat?.parentConversationId !== effectiveRoot) return;
    const pin: PreviewPin = { root: effectiveRoot, owner, artifactId: artifact.id };
    // Offloaded artifacts, reply decks, reply narrations and the local tools (video studio, transcription)
    // are not fenced blocks of a reply, so the pin keeps them.
    if (artifact.offloadRefId || artifact.wholeReply || artifact.localTool) pin.offloaded = artifact;
    setPins(previous => [pin, ...previous.filter(item => item.owner !== owner)]);
    if (artifact.localTool && artifact.language === "video") setStudios(previous => previous.includes(owner) ? previous : [...previous, owner]);
  }, []);

  // A deleted conversation's pins and studio go with it, so its studio's images and export are released.
  const forget = useCallback((id: string) => {
    setPins(previous => previous.filter(pin => pin.root !== id && pin.owner !== id));
    setStudios(previous => previous.includes(id) ? previous.filter(owner => owner !== id) : previous);
  }, []);

  const reconcile = useCallback((conversations: Conversation[]) => {
    const ids = new Set(conversations.map(chat => chat.id));
    setPins(previous => {
      const live = previous.filter(pin => ids.has(pin.root) && ids.has(pin.owner));
      return live.length === previous.length ? previous : live;
    });
    setStudios(previous => {
      const live = previous.filter(owner => ids.has(owner));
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
    // A local tool (video studio, transcription) is not a version of the replies' artifacts, so it is not listed.
    if (path && offloaded && !offloaded.wholeReply && !offloaded.localTool && (!offloaded.messageId || path.some(node => node.id === offloaded.messageId))) {
      artifacts.push(offloaded);
    }
    return artifacts;
  }, [path, active?.offloaded]);
  const tool = path && active?.offloaded?.localTool ? active.offloaded : undefined;
  const selected = tool ?? versions.find(item => item.id === active?.artifactId);
  useEffect(() => {
    if (!active?.artifactId || !path || selected) return;
    // The branch no longer contains this message. Follow the same owner's active branch.
    setPins(previous => previous.map(pin => pin === active ? { root: pin.root, owner: pin.owner } : pin));
  }, [active, path, selected]);

  return { owner, versions, artifact: selected ?? versions[versions.length - 1] ?? null,
    autoOwner: selected || (active?.artifactId && !path) ? null : owner, studios, choose, forget, reconcile };
}
