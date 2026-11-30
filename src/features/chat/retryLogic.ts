/**
 * Resolves Enter in the retry-model filter input.
 * Always prioritizes the top matched model in the filtered catalog; never
 * submits a half-typed filter string as a raw API model ID (D-12).
 */
export function resolveRetryEnterModel(
  filteredModels: ReadonlyArray<{ id: string }>,
): string | null {
  return filteredModels.length > 0 ? filteredModels[0].id : null;
}

/**
 * Resolves the target model for 1-click same-model retry (U-02).
 */
export function resolveQuickRetryModel(
  currentModel: string | null,
  models: ReadonlyArray<{ id: string }>,
): string | null {
  const cleanCurrent = currentModel?.trim();
  if (cleanCurrent) return cleanCurrent;
  return models[0]?.id ?? null;
}
