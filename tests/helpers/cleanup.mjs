/** Releases every resource in order and preserves both test-body and cleanup failures. */
export async function cleanupResources(actions, bodyError) {
  const errors = bodyError === undefined ? [] : [bodyError];
  for (const action of actions) {
    try { await action(); } catch (error) { errors.push(error); }
  }
  if (errors.length === 1 && bodyError !== undefined) throw bodyError;
  if (errors.length) throw new AggregateError(errors, "Test resources could not be released cleanly");
}

const deferred = new WeakMap();

/**
 * Registers `release` to run when test context `t` ends. node:test runs `t.after` hooks in
 * registration order and skips the rest once one throws, so a temp folder registered first
 * would be removed while the server and browser using it still run, and they would leak.
 * Releases here run newest first, and every one runs even after another fails.
 */
export function deferCleanup(t, release) {
  let stack = deferred.get(t);
  if (!stack) {
    stack = [];
    deferred.set(t, stack);
    t.after(() => cleanupResources(stack.splice(0).reverse()));
  }
  stack.push(release);
}
