# Recovery activation generation fencing

Each native editor activation receives a fresh generation token, even when the reopened document has the same document ID. Native recovery writes, journal appends, compaction, save checkpointing, and retirement require the active document ID and generation while holding the recovery lock. A delayed frontend journal response is acknowledged only if its engine, document ID, and generation are still current.

Opening or reloading the same document ID resets its prior snapshot and journal while preserving staged assets from the newly opened archive. Accepting a recovered session similarly writes a fresh snapshot and clears the already-replayed disk journal. Switching to another document retires the previous session before activating the new one.

The editor remains unavailable until startup recovery is checked, the recovery decision is completed, and native session activation plus its initial snapshot succeed. A failed initialization presents a retry action rather than enabling edits against an unactivated recovery session.

## Verification

- `recovery_activation_generation_fences_reopening_the_same_document_id` checks that activating a second generation for the same ID invalidates the first, that snapshot writes preserve the active generation, and that reset activation removes the stale recovery snapshot.
- `cargo test -p vekta-core -p vekta-wasm -p vekta-desktop` exercises recovery validation, native storage, and WASM recovery behavior.
- `pnpm exec playwright test tests/ui/editor-workflows.spec.ts` exercises the editor workflows after the lifecycle changes.

These checks do not replace native Windows fault-injection coverage for a delayed IPC response racing close, switch, or same-path reopen. That remains an M02.5 qualification item.
