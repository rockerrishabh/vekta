import { expect, test } from "@playwright/test";

// RLC-01 / PR4D.1: exercise the exact production boundary simulation
// EditorShell's recovery flush calls before admitting journal batches.
// This is a module-level integration test of the shipped function (not a
// replica); it does not replace native Tauri/WebView2 IPC qualification.
import { simulateJournalBatch } from "../../src/lib/recovery-boundary";

test("undo crossing is detected only past the retained boundary", () => {
  // Checkpoint retained 10 of 100 live undo entries (90 pruned away).
  const tenUndos = simulateJournalBatch(
    100,
    0,
    90,
    0,
    Array.from({ length: 10 }, () => "undo"),
  );
  expect(tenUndos.crossed).toBe(false);
  expect(tenUndos.undoAfter).toBe(90);
  expect(tenUndos.redoAfter).toBe(10);

  const elevenUndos = simulateJournalBatch(
    100,
    0,
    90,
    0,
    Array.from({ length: 11 }, () => "undo"),
  );
  expect(elevenUndos.crossed).toBe(true);
});

test("redo crossing is detected symmetrically", () => {
  const tenRedos = simulateJournalBatch(
    0,
    100,
    0,
    90,
    Array.from({ length: 10 }, () => "redo"),
  );
  expect(tenRedos.crossed).toBe(false);
  expect(tenRedos.redoAfter).toBe(90);

  const elevenRedos = simulateJournalBatch(
    0,
    100,
    0,
    90,
    Array.from({ length: 11 }, () => "redo"),
  );
  expect(elevenRedos.crossed).toBe(true);
});

test("apply resets simulated redo depth", () => {
  const result = simulateJournalBatch(100, 100, 90, 90, [
    ...Array.from({ length: 5 }, () => "undo"),
    "apply_transaction",
    ...Array.from({ length: 11 }, () => "redo"),
  ]);
  // After the apply, redo depth is 0, so redo records cross immediately.
  expect(result.crossed).toBe(true);
  expect(result.redoAfter).toBe(0);
});

test("no pruning means only depth exhaustion crosses", () => {
  const fifty = simulateJournalBatch(
    50,
    0,
    0,
    0,
    Array.from({ length: 50 }, () => "undo"),
  );
  expect(fifty.crossed).toBe(false);
  expect(fifty.undoAfter).toBe(0);

  const fiftyOne = simulateJournalBatch(
    50,
    0,
    0,
    0,
    Array.from({ length: 51 }, () => "undo"),
  );
  expect(fiftyOne.crossed).toBe(true);
});
