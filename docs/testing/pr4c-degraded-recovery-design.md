# PR 4C — Degraded (snapshot-only) recovery: design gate

Status: **DESIGN GATE — no implementation in this change.** This document
records the architecture, eligibility rules, and acceptance tests that a
future PR 4C implementation must satisfy. It also registers blocker
RLC-01 (recovery writer/reader lifecycle) with the policy options PR 4D
must choose between.

## 1. Problem

PR 4B made recovery replay deterministically bounded. Two failure classes
now return errors where recovery previously (unbounded, or panicking)
attempted full reconstruction:

1. Valid snapshots whose undo/redo history reservation exceeds the work
   budget (or whose history is corrupt) fail `RecoverySnapshot::validate`.
2. Valid snapshots whose journal replay fails (budget, execution, or
   revision-chain errors) fail `EditorSession::from_recovery`.

In both cases the _scene document_ in the snapshot may be perfectly
valid, yet the user loses all recoverable work. `load_bundle_for_doc`
today propagates the `from_recovery` error with `?`, so the frontend
never sees a degraded option. PR 4C adds an explicit, consented,
snapshot-only recovery mode for exactly these cases.

## 2. Eligibility: scene validation ≠ history validation

`RecoverySnapshot::validate` currently conflates two checks:

- **Scene checks** — document identity match, `Document::validate()`
  (ownership, cycles, depth, guides, geometry finiteness), active-page
  and file-path sanity.
- **History checks** — bounded reconstruction of undo/redo stacks and
  inverse/forward equivalence.

PR 4C splits them (implementation sketch, core):

```
RecoverySnapshot::validate_scene(&self)
  -> document_id match + document.validate() + active_page + file_path checks

RecoverySnapshot::validate_with_meter(meter)   // existing full validation
  = validate_scene() + history reconstruction under meter

RecoverySnapshot::degraded_eligibility(meter)
  -> SceneInvalid(error)                    // not eligible
   | SceneValidHistoryIntact                 // full path available
   | SceneValidHistoryDegraded { reason }    // budget | history-corrupt
```

Degraded eligibility requires **scene validity**. History failure —
whether budget exhaustion or reconstruction mismatch — is the trigger
for degraded mode, not a blocker. Journal replay failure with a
scene-valid, history-valid snapshot is likewise degraded-eligible
(snapshot-only: post-snapshot journal edits are the loss being
consented to). Asset validation failure is **not** eligible (see §4):
assets are part of the document's current state, not its history.

Error classification for the dialog must distinguish at least:
`budget` (work limit), `history` (reconstruction mismatch/corruption),
`journal` (replay failure at record N). PR 4B's typed
`RecoveryBudgetExhausted` makes the budget case exact; other history
failures surface as existing `RecoveryError`/`InvalidDocument` classes
from the history phase only.

## 3. Fresh-identity degraded flow (native)

Given a scene-valid snapshot under original id `O`, generation `g_O`,
assets staged under `O`:

1. Load + fully validate staged assets under `O` (S14 loader: digest
   keys, bounds, hashes). Any failure aborts degradation with an
   explicit error; `O`'s files remain untouched.
2. Mint `N = DocumentId::new()` and a fresh generation `g_N` (supplied
   by the frontend `crypto.randomUUID()` pattern already in use).
3. `activate_session(N, g_N, None, false)` — writes the active meta for
   `N` (single-slot `active.json`; `O`'s files are not touched, but
   `O`'s generation is fenced out of further recovery writes).
4. `stage_assets(N, validated_assets)` — S14 staging under `N`.
   Crash here leaves an orphan `N` directory and intact `O` evidence;
   orphan directories are discoverable by the existing scan fallback
   and harmless.
5. Rewrite snapshot for `N`: `document_id = N`, `document.id = N`,
   `undo_stack = []`, `redo_stack = []`, `saved_undo_depth = Some(0)`,
   `file_path = None`. Node/page/guide ids are unchanged (only the
   document identity is fresh), so no id remapping is needed.
   `write_snapshot` (which validates) must pass.
6. Return a degraded pending bundle whose JSON is the rewritten
   snapshot with an empty journal, plus the _original_ path as
   informational metadata and the degradation reason/revision.

Ordering note: activation (step 3) precedes snapshot/staging writes
because both `write_snapshot` and recovery appends require the active
generation for `N`. A crash between steps leaves `O` fully intact and
at worst an orphaned partial `N`, which the scan fallback surfaces as
its own (full-validation) pending recovery on next launch.

## 4. Asset transfer rules

- Assets are loaded from `O` with the S14 loader (which resolves
  backup/staging generations). The _resolved valid set_ is transferred;
  its source generation is logged, not silently chosen between
  conflicting sets — loader order (current → backup → staging) is the
  documented rule from S14.
- Transfer re-stages under `N` through the S14 stager (digest-verified
  on the next load). No byte-level copying outside the loader/stager.
- Missing/corrupt required assets abort degradation entirely. There is
  no "degraded without assets" mode in this design: embedded payloads
  are document content, and silently dropping them would violate the
  no-silent-loss rule.

## 5. Frontend contract

- `PendingRecoveryPayload` gains a degraded variant, e.g.
  `{ kind: "degraded", reason, snapshot_revision, original_file_path }`
  alongside the prepared bundle JSON.
- The confirmation dialog must disclose, in plain terms: the snapshot
  revision that will be restored, that edits recorded only in the
  journal after that revision may be missing, and that undo/redo
  history will start empty. Generic "Restore?" copy is insufficient.
- On confirm: load via the existing `load_recovery_json` path (the
  prepared bundle is an ordinary snapshot+journal it already accepts);
  set the informational recovered path (S13 separation — never the
  save target); activate native recovery for `N` with the fresh
  generation and `file_path = null`.
- Save As is mandatory before the document gains a file destination:
  with `file_path = None` in the rewritten snapshot and no authorized
  target, the existing S13 flows already enforce this (manual save
  picks a dialog-authorized destination; file autosave stays off;
  crash-recovery journaling under `N` works immediately, so edits made
  in degraded mode are themselves recoverable at full fidelity).
- Declining offers the existing discard path for `O` unchanged.

## 6. Retirement of original evidence

Original evidence (`O`'s snapshot, journal, assets) is never modified
by degradation preparation. It becomes eligible for retirement only
when **both** hold:

1. The recovered document is durable independent of `O`: either a
   completed Save As (file written and fingerprint-verified by the
   existing fenced save), or a completed checkpoint under `N`
   (snapshot + staged assets written and generation-active), **and**
2. The user explicitly confirms removal of the original recovery data
   in a dedicated dialog naming `O`'s path/revision.

Retirement mechanism (sketch): hash-verify `O`'s snapshot file against
the digest recorded when the degraded bundle was prepared; on match,
remove `O`'s directory. Generation fencing is not used for this
operation because the active slot belongs to `N`; directory identity +
content hash is the guard. On mismatch, refuse and report (evidence
may have been superseded by a newer full recovery — do not delete).
Retirement is never automatic and never part of degradation prep.

Open design point for implementation: whether the completion dialog in
step 2(2) is offered immediately after Save As or deferred to the next
startup recovery prompt. Default recommendation: immediately after the
first successful Save As in degraded mode, with an explicit
"Keep original recovery files" choice that defers indefinitely.

## 7. Acceptance tests for the future PR 4C

Core:

- Scene-invalid snapshot (broken ownership) → not degraded-eligible.
- Scene-valid + over-budget history (PR4B crafted fixture) →
  degraded-eligible with reason `budget`; scene phase alone passes.
- Scene-valid + corrupt history (inverse mismatch) → eligible with
  reason `history`.
- Journal replay failure with valid snapshot+history → eligible with
  reason `journal`; snapshot-only result equals snapshot document.
- `validate_with_meter` full path unchanged for intact histories
  (existing suites green).

Native/storage:

- Degradation prep leaves `O` snapshot/journal/assets byte-identical.
- Fresh identity: `N ≠ O`, node/page ids unchanged, stacks empty,
  `file_path = None`, active generation is `N`'s; stale `O` generation
  writes are fenced (`require_generation`).
- Asset transfer: valid set under `N` loads equal via S14 loader;
  corrupt/missing asset under `O` aborts degradation, `O` intact.
- Crash between prep steps (simulated states): either no `N` exists,
  or a complete-but-unconfirmed `N` exists, and `O` is always intact.
- Retirement: refuses on hash mismatch; removes only `O` on match;
  `N`'s recovery remains loadable afterwards.
- S13 interaction: after degraded load, `verify_authorized_path(O_path)`
  still rejects until a dialog save authorizes a destination.

Frontend (Playwright, where the harness supports it):

- Degraded dialog copy/reason rendering; confirm loads snapshot-only
  session with empty history; decline discards via existing flow.
- First manual save invokes the native picker; autosave does not
  target the historical path.

## 8. RLC-01 — Recovery writer/reader lifecycle blocker (PR 4D)

**Registration:** RLC-01 is P0/Tier A. Normal editing grows the
snapshot undo stack without bound; at ~2,000 entries on a 1k-node
document the history reservation exceeds the 16M-unit replay budget,
so the current writer produces snapshots the current reader rejects.
PR 4C mitigates user impact (degraded recovery) but does **not**
close RLC-01: the supported writer must not produce normal recovery
checkpoints its supported reader cannot fully restore.

Options compared (selection is PR 4D's, with tests):

| Option                                   | Mechanism                                                                                                                                          | Trade-off                                                                                                                                                                                                    |
| ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| A. Bounded retention at snapshot capture | `to_recovery_snapshot` prunes the _snapshot copy's_ undo stack (oldest first) until projected reservation ≤ budget; live session history untouched | Crash recovery loses deep undo beyond the retention window — a documented history-retention policy, edits unaffected. Dynamic cap depends on document size (units/entry), computed from the same meter math. |
| B. History segmentation                  | Snapshot references multiple history segment files with independent budgets                                                                        | No history loss, but new format, new compaction/GC rules, largest scope.                                                                                                                                     |
| C. Separation via PR 4C                  | Writer unchanged; reader falls back to degraded snapshot-only when over budget                                                                     | No writer change; full restore still impossible for long sessions — treats symptom, deep undo lost on every crash for large histories.                                                                       |
| D. Budget-aware checkpoint admission     | At checkpoint time (storage), estimate units; if over, prune (A) at the snapshot being written and record the retained depth in metadata           | Same retention semantics as A but enforced at the durability boundary where the guarantee matters; snapshot capture in core stays pure.                                                                      |

Recommended direction (for PR 4D design): **D with A's semantics** —
the checkpoint writer prunes the snapshot copy to fit the reader
budget, records retained history depth in snapshot metadata, and the
retention policy (units-based, document-size-dependent) is documented
where users configure recovery. Non-negotiable invariant for PR 4D
acceptance: a long-running ordinary-editing simulation (≥10,000
transactions across representative document sizes) followed by
crash/restart produces checkpoints that validate within budget —
no silent history discard beyond the documented retention policy,
and never any loss of document edits. Simply raising the 16M budget
is rejected without measured justification tied to this invariant.

## 9. Explicit non-goals

- No verified-prefix journal salvage (deferred indefinitely).
- No snapshot-only mode that skips asset validation.
- No automatic retirement or overwriting of original evidence.
- No change to S13 authorization semantics (degraded bundles inherit
  the informational-path separation).
- No RLC-01 fix in PR 4C; PR 4D is separately scheduled and gates M03
  independently of PR 4C landing.
