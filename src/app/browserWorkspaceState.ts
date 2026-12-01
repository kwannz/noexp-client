import { useCallback, useMemo, useReducer, useState, type SetStateAction } from "react";
import type { BrowserExecResult, BrowserSpaceState } from "@/core/bindings";

interface BrowserWorkspaceState {
  spaces: BrowserSpaceState[];
  results: ReadonlyMap<string, BrowserExecResult>;
}

type BrowserWorkspaceAction =
  | { type: "spaces"; update: SetStateAction<BrowserSpaceState[]> }
  | { type: "result"; result: BrowserExecResult };

export function reduceBrowserWorkspace(
  previous: BrowserWorkspaceState,
  action: BrowserWorkspaceAction,
): BrowserWorkspaceState {
  if (action.type === "result") {
    const { result } = action;
    if (!previous.spaces.some((space) => space.spaceId === result.spaceId)) return previous;
    return { ...previous, results: new Map(previous.results).set(result.spaceId, result) };
  }
  const spaces = typeof action.update === "function" ? action.update(previous.spaces) : action.update;
  const live = new Set(spaces.map((space) => space.spaceId));
  const results = new Map([...previous.results].filter(([id]) => live.has(id)));
  return { spaces, results };
}

export function useBrowserWorkspaceState(conversationId: string | null, savedSpaceId: string | null) {
  const [browserWorkspace, dispatchBrowser] = useReducer(reduceBrowserWorkspace, {
    spaces: [], results: new Map<string, BrowserExecResult>(),
  });
  const setSpaces = useCallback((update: SetStateAction<BrowserSpaceState[]>) => {
    dispatchBrowser({ type: "spaces", update });
  }, []);
  const setLastExecResult = useCallback((result: BrowserExecResult) => {
    dispatchBrowser({ type: "result", result });
  }, []);
  const allSpaces = browserWorkspace.spaces;
  const spaces = useMemo(
    () => allSpaces.filter((space) => space.conversationId === conversationId),
    [allSpaces, conversationId],
  );
  const [selectedSpaceIds, setSelectedSpaceIds] = useState<Record<string, string>>({});
  const setActiveSpaceId = useCallback((spaceId: string) => {
    setSelectedSpaceIds((previous) => ({ ...previous, [conversationId ?? ""]: spaceId }));
  }, [conversationId]);
  const selectedSpaceId = selectedSpaceIds[conversationId ?? ""];
  const activeSpaceId = spaces.find((space) => space.spaceId === selectedSpaceId)?.spaceId
    ?? spaces.find((space) => space.spaceId === savedSpaceId)?.spaceId
    ?? spaces[spaces.length - 1]?.spaceId ?? null;
  const lastExecResult = activeSpaceId ? browserWorkspace.results.get(activeSpaceId) ?? null : null;
  return { spaces, setSpaces, activeSpaceId, setActiveSpaceId, lastExecResult, setLastExecResult };
}
