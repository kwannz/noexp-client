/**
 * 职责：记忆宫殿配置草稿校验、多读单写挂载序列计算及宫殿记忆 JSON 导入导出的纯函数逻辑。
 * 边界与依赖：仅依赖 `@/core/bindings` 与 `@/core/log`，零副作用、零跨特性依赖。
 * 核心不变量/约束：`palaceIds[0]` 恒为唯一默认写入宫殿；导入 JSON 经 `isRecord`/`isMemorySource` 类型守卫严格窄化，零 `as` 断言。
 */
import type { MemoryEntry, MemorySource, PalaceConfig } from "@/core/bindings";
import { logWarn } from "@/core/log";

export function createEmptyPalaceDraft(): PalaceConfig {
  return {
    id: "",
    name: "",
    backend: "embedded_sqlite",
    externalUrl: null,
    externalApiKey: "",
    hasExternalApiKey: false,
    chunkSize: 512,
    chunkOverlap: 64,
    updatedAt: "",
  };
}

export function validatePalaceDraft(draft: PalaceConfig): string | null {
  if (!draft.name.trim()) return "Palace name is required.";
  if (draft.backend === "qdrant") {
    const rawUrl = draft.externalUrl?.trim() ?? "";
    if (!rawUrl) return "Qdrant URL is required for the external Qdrant backend.";
    try {
      const parsed = new URL(rawUrl);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return "Qdrant URL must use http:// or https://.";
      }
    } catch (err) {
      return err ? "Qdrant URL is not a valid URL." : "Qdrant URL is not a valid URL.";
    }
  }
  if (!Number.isFinite(draft.chunkSize) || draft.chunkSize < 64) {
    return "Chunk size must be at least 64 characters.";
  }
  return null;
}

export function toggleMountPalace(currentMountedIds: ReadonlyArray<string>, palaceId: string): string[] {
  const clean = palaceId.trim();
  if (!clean) return [...currentMountedIds];
  return currentMountedIds.includes(clean)
    ? currentMountedIds.filter((id) => id !== clean)
    : [...currentMountedIds, clean];
}

export function setDefaultWritablePalace(currentMountedIds: ReadonlyArray<string>, palaceId: string): string[] {
  const clean = palaceId.trim();
  if (!clean) return [...currentMountedIds];
  return [clean, ...currentMountedIds.filter((id) => id !== clean)];
}

export function buildPalaceExportJson(palaceName: string, entries: ReadonlyArray<MemoryEntry>): string {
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

function isRecord(val: unknown): val is Record<string, unknown> {
  return typeof val === "object" && val !== null && !Array.isArray(val);
}

function isMemorySource(val: unknown): val is MemorySource {
  return (
    val === "auto_distill" ||
    val === "explicit_user" ||
    val === "explicit_model" ||
    val === "tool_artifact"
  );
}

export function parsePalaceImportJson(rawJson: string, targetPalaceId: string): MemoryEntry[] | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson);
  } catch (err) {
    logWarn("memory", "parse_import_json_failed", err);
    return null;
  }

  const rawList = Array.isArray(parsed)
    ? parsed
    : isRecord(parsed) && Array.isArray(parsed.entries)
      ? parsed.entries
      : null;
  if (!rawList) return null;

  const entries: MemoryEntry[] = [];
  for (const item of rawList) {
    if (!isRecord(item)) continue;
    const content = typeof item.content === "string" ? item.content.trim() : "";
    if (!content) continue;
    entries.push({
      id: typeof item.id === "string" ? item.id : "",
      palaceId: targetPalaceId,
      room: typeof item.room === "string" && item.room.trim() ? item.room.trim() : "general",
      content,
      source: isMemorySource(item.source) ? item.source : "explicit_user",
      conversationId: typeof item.conversationId === "string" ? item.conversationId : null,
      messageId: typeof item.messageId === "string" ? item.messageId : null,
      createdAt:
        typeof item.createdAt === "string" && item.createdAt.trim()
          ? item.createdAt
          : new Date().toISOString(),
    });
  }
  return entries;
}
