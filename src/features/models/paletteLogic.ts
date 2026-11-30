export type PaletteEnterAction =
  | { type: "select"; modelId: string }
  | { type: "noop" };

/**
 * Resolves Enter in the Model Command Palette search box.
 * Only selects an existing matched model; arbitrary search text is never
 * silently registered as a persistent custom model on Enter (D-11).
 */
export function resolvePaletteEnter(
  filteredModels: ReadonlyArray<{ id: string }>,
  cursor: number,
): PaletteEnterAction {
  if (filteredModels.length === 0) {
    return { type: "noop" };
  }
  const safeIndex =
    cursor >= 0 && cursor < filteredModels.length ? cursor : 0;
  return { type: "select", modelId: filteredModels[safeIndex].id };
}
