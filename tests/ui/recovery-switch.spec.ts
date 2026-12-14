import { expect, test } from "@playwright/test";

import { switchDocument } from "../../src/lib/recovery-switch";

// M02.9 P6 (Finding 9): recovery retirement ordering at the document
// switch boundary. These are pure ordering tests over injected steps —
// the native store semantics are covered deterministically in
// src-tauri/tests/storage_tests.rs
// (`retire_after_switch_preserves_successor_and_fences_stale_generation`).

function recorder() {
  const calls: string[] = [];
  return {
    calls,
    steps: {
      load: () => {
        calls.push("load");
      },
      activate: async () => {
        calls.push("activate");
      },
      shouldRetirePrevious: () => true,
      retirePrevious: async () => {
        calls.push("retire");
      },
    },
  };
}

test("load failure preserves previous recovery: activate and retire never run", async () => {
  const { calls, steps } = recorder();
  await expect(
    switchDocument({
      ...steps,
      load: () => {
        calls.push("load");
        throw new Error("load failed");
      },
    }),
  ).rejects.toThrow("load failed");
  expect(calls).toEqual(["load"]);
});

test("activation failure preserves previous recovery: retire never runs", async () => {
  const { calls, steps } = recorder();
  await expect(
    switchDocument({
      ...steps,
      activate: async () => {
        calls.push("activate");
        throw new Error("activate failed");
      },
    }),
  ).rejects.toThrow("activate failed");
  expect(calls).toEqual(["load", "activate"]);
});

test("successful switch to a different document retires previous recovery last", async () => {
  const { calls, steps } = recorder();
  const outcome = await switchDocument(steps);
  expect(calls).toEqual(["load", "activate", "retire"]);
  expect(outcome).toEqual({ retiredPrevious: true, retireError: null, skippedStale: false });
});

test("same-document switch skips retirement", async () => {
  const { calls, steps } = recorder();
  const outcome = await switchDocument({ ...steps, shouldRetirePrevious: () => false });
  expect(calls).toEqual(["load", "activate"]);
  expect(outcome.retiredPrevious).toBe(false);
});

test("stale switch skips retirement without disturbing the completed switch", async () => {
  const { calls, steps } = recorder();
  const outcome = await switchDocument({ ...steps, isCurrent: () => false });
  expect(calls).toEqual(["load", "activate"]);
  expect(outcome).toEqual({ retiredPrevious: false, retireError: null, skippedStale: true });
});

test("retirement failure is observable in the outcome, not thrown past the switch", async () => {
  const { calls, steps } = recorder();
  const outcome = await switchDocument({
    ...steps,
    retirePrevious: async () => {
      calls.push("retire");
      throw new Error("retire failed");
    },
  });
  expect(calls).toEqual(["load", "activate", "retire"]);
  expect(outcome.retiredPrevious).toBe(false);
  expect(outcome.retireError).toBeInstanceOf(Error);
  expect((outcome.retireError as Error).message).toBe("retire failed");
});
