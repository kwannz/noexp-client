import type {
  MemoryEntry,
  MemorySource,
  PalaceConfig,
} from "@/core/bindings";

/**
 * Local adapter type reserving external Qdrant keychain credential fields
 * ahead of Stage 5C `PalaceConfig` contract expansion (#92 / #94).
 */
export interface PalaceDraftConfig extends PalaceConfig {
  externalApiKey?: string;
  hasExternalApiKey?: boolean;
}

export function createEmptyPalaceDraft(): PalaceDraftConfig {
  return {
    id: "",
    name: "",
    backend: "embedded_sqlite",
    externalUrl: null,
    externalApiKey: "",
    hasExternalApiKey: false,
    embeddingModel: "text-embedding-3-small",
    embeddingDim: 1536,
    chunkSize: 512,
    chunkOverlap: 64,
    keywordOnly: false,
    updatedAt: "",
  };
}

/**
 * Validates a palace draft before saving.
 */
export function validatePalaceDraft(draft: PalaceDraftConfig): string | null {
  if (!draft.name.trim()) {
    return "Palace name is required.";
  }
  if (draft.backend === "qdrant") {
    const rawUrl = draft.externalUrl?.trim() ?? "";
    if (!rawUrl) {
      return "Qdrant URL is required for the external Qdrant backend.";
    }
    try {
      const parsed = new URL(rawUrl);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return "Qdrant URL must use http:// or https://.";
      }
    } catch {
      return "Qdrant URL is not a valid URL.";
    }
  }
  if (!Number.isFinite(draft.embeddingDim) || draft.embeddingDim < 1) {
    return "Vector dimension must be a positive integer.";
  }
  if (!Number.isFinite(draft.chunkSize) || draft.chunkSize < 64) {
    return "Chunk size must be at least 64 characters.";
  }
  return null;
}

/**
 * Toggles mounting a palace for a conversation while preserving the multi-read /
 * single-write ordering invariant (`palaceIds[0]` is the sole writable palace).
 */
export function toggleMountPalace(
  currentMountedIds: ReadonlyArray<string>,
  palaceId: string,
): string[] {
  const clean = palaceId.trim();
  if (!clean) return [...currentMountedIds];
  if (currentMountedIds.includes(clean)) {
    return currentMountedIds.filter((id) => id !== clean);
  }
  return [...currentMountedIds, clean];
}

/**
 * Promotes `palaceId` to index 0 (`palaceIds[0]`) so it becomes the conversation's
 * sole default write target while keeping all other mounted palaces read-only.
 */
export function setDefaultWritablePalace(
  currentMountedIds: ReadonlyArray<string>,
  palaceId: string,
): string[] {
  const clean = palaceId.trim();
  if (!clean) return [...currentMountedIds];
  const rest = currentMountedIds.filter((id) => id !== clean);
  return [clean, ...rest];
}

/**
 * Serializes exported palace memories to pretty JSON.
 */
export function buildPalaceExportJson(
  palaceName: string,
  entries: ReadonlyArray<MemoryEntry>,
): string {
  return JSON.stringify(
    {
      format: "noexp-memory-palace-v1",
      palaceName,
      exportedAt: new Date().toISOString(),
      entries,
    },
    null,
    2,
  );
}

const VALID_SOURCES = new Set<MemorySource>([
  "auto_distill",
  "explicit_user",
  "explicit_model",
  "tool_artifact",
]);

/**
 * Parses an imported palace JSON file (accepts either a raw `MemoryEntry[]`
 * array or `{ entries: MemoryEntry[] }`) and normalizes fields for `palaceId`.
 */
export function parsePalaceImportJson(
  rawJson: string,
  targetPalaceId: string,
): MemoryEntry[] | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson);
  } catch (err) {
    console.warn("[memory] failed to parse import JSON:", err);
    return null;
  }

  const rawList = Array.isArray(parsed)
    ? parsed
    : typeof parsed === "object" &&
        parsed !== null &&
        Array.isArray((parsed as { entries?: unknown }).entries)
      ? (parsed as { entries: unknown[] }).entries
      : null;

  if (!rawList) return null;

  const entries: MemoryEntry[] = [];
  for (const item of rawList) {
    if (typeof item !== "object" || item === null) continue;
    const obj = item as Record<string, unknown>;
    const content = typeof obj.content === "string" ? obj.content.trim() : "";
    if (!content) continue;
    const rawSource = typeof obj.source === "string" ? obj.source : "explicit_user";
    const source: MemorySource = VALID_SOURCES.has(rawSource as MemorySource)
      ? (rawSource as MemorySource)
      : "explicit_user";
    entries.push({
      id: typeof obj.id === "string" ? obj.id : "",
      palaceId: targetPalaceId,
      room:
        typeof obj.room === "string" && obj.room.trim()
          ? obj.room.trim()
          : "general",
      content,
      source,
      conversationId:
        typeof obj.conversationId === "string" ? obj.conversationId : null,
      messageId: typeof obj.messageId === "string" ? obj.messageId : null,
      createdAt:
        typeof obj.createdAt === "string" && obj.createdAt.trim()
          ? obj.createdAt
          : new Date().toISOString(),
    });
  }
  return entries;
}
