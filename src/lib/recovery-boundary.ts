/**
 * RLC-01 retained-history boundary simulation (PR4D.1).
 *
 * A journal Undo/Redo record is replay-safe only while the simulated
 * live depth stays above the number of oldest entries pruned away at
 * the last checkpoint: replay starts from the retained stacks, and
 * each applied/undone/redone record mirrors the live depth. EditorShell
 * calls this for every flush batch before admission; a crossing batch
 * forces a checkpoint first instead of being appended.
 */
export interface JournalDepthSimulation {
  crossed: boolean;
  undoAfter: number;
  redoAfter: number;
}

export function simulateJournalBatch(
  ackedUndo: number,
  ackedRedo: number,
  droppedUndo: number,
  droppedRedo: number,
  kinds: readonly string[],
): JournalDepthSimulation {
  let simUndo = ackedUndo;
  let simRedo = ackedRedo;
  let crossed = false;
  for (const kind of kinds) {
    if (kind === "undo") {
      if (simUndo <= droppedUndo) crossed = true;
      simUndo = Math.max(0, simUndo - 1);
      simRedo += 1;
    } else if (kind === "redo") {
      if (simRedo <= droppedRedo) crossed = true;
      simRedo = Math.max(0, simRedo - 1);
      simUndo += 1;
    } else {
      simUndo += 1;
      simRedo = 0;
    }
  }
  return { crossed, undoAfter: simUndo, redoAfter: simRedo };
}
