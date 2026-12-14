/**
 * Document-switch ordering for native recovery retirement (M02.9 P6,
 * Finding 9).
 *
 * The previous document's recovery must survive a failed switch: the
 * new document is loaded and its recovery session activated first, and
 * only then is the previous document's recovery retired (via the
 * native after-switch retirement, which preserves the successor's
 * active metadata). Retiring before the load — the previous ordering —
 * destroyed the previous recovery evidence whenever the load threw.
 *
 * Failure contract:
 * - `load` or `activate` throws: the error propagates and retirement
 *   is never attempted; previous recovery evidence is preserved.
 * - `shouldRetirePrevious` is false (same document, or nothing to
 *   retire): retirement is skipped.
 * - `isCurrent` reports false: retirement is skipped as stale; the
 *   switch itself has already completed on the new document.
 * - `retirePrevious` throws: the failure is returned in the outcome
 *   instead of thrown, so the caller surfaces it (status error) while
 *   keeping the completed switch; evidence preservation is then the
 *   native store's contract (a failed retirement deletes nothing it
 *   could not complete — see `retire_document_after_switch`).
 */
export interface DocumentSwitchOutcome {
  retiredPrevious: boolean;
  retireError: unknown | null;
  skippedStale: boolean;
}

export interface DocumentSwitchSteps {
  load: () => void | Promise<void>;
  activate: () => Promise<void>;
  shouldRetirePrevious: () => boolean;
  retirePrevious: () => Promise<void>;
  isCurrent?: () => boolean;
}

export async function switchDocument(steps: DocumentSwitchSteps): Promise<DocumentSwitchOutcome> {
  await steps.load();
  await steps.activate();
  if (!steps.shouldRetirePrevious()) {
    return { retiredPrevious: false, retireError: null, skippedStale: false };
  }
  if (steps.isCurrent !== undefined && !steps.isCurrent()) {
    return { retiredPrevious: false, retireError: null, skippedStale: true };
  }
  try {
    await steps.retirePrevious();
    return { retiredPrevious: true, retireError: null, skippedStale: false };
  } catch (error) {
    return { retiredPrevious: false, retireError: error, skippedStale: false };
  }
}
