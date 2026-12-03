/** Releases every resource in order and preserves both test-body and cleanup failures. */
export async function cleanupResources(actions, bodyError) {
  const errors = bodyError === undefined ? [] : [bodyError];
  for (const action of actions) {
    try { await action(); } catch (error) { errors.push(error); }
  }
  if (errors.length === 1 && bodyError !== undefined) throw bodyError;
  if (errors.length) throw new AggregateError(errors, "Test resources could not be released cleanly");
}
