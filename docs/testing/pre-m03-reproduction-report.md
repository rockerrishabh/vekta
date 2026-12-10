# Pre-M03 reproduction report

Evidence from the reproduction spike (see the four-round grill decision
register). Classifications use the Round 3 taxonomy. Statuses: REPRODUCED,
SOURCE-CONFIRMED, NOT REPRODUCED, ALREADY FIXED, INCORRECT ASSERTION,
INCONCLUSIVE — TIMEBOX EXHAUSTED, ENVIRONMENT-BLOCKED, NOT RUN.

## Pilot (executed 2026-12-11)

Environment: AMD Ryzen 5 4600H, 15.4 GB RAM, Windows 11 Pro,
rustc 1.100.1 (local toolchain; declared MSRV is 1.94), commit `3b36bf3`.
Method: temporary integration-test harness
(`crates/vekta-core/tests/pre_m03_pilot_probe.rs`, removed after capture;
no production code was changed). Behavior probes ran under the default
test profile; timing probes ran `--release`.

### S01 — Unicode hex parser: REPRODUCED (P0)

Command:
`cargo test -p vekta-core --test pre_m03_pilot_probe s01_unicode_hex_parser_outcomes -- --exact --nocapture`

Controls behaved correctly: `#EF4444` parsed, `gggggg` and `12`
returned `Err(InvalidColor(..))`. All three malformed-Unicode inputs
panic (caught by the harness):

- `"€abc"` (6 bytes) → panic at `model.rs:205`: end byte index 2 is not
  a char boundary; it is inside '€' (bytes 0..3 of string)
- `"€€"` (6 bytes) → same panic at `model.rs:205`
- `"abc€"` (6 bytes) → panic at `model.rs:207`: end byte index 4 is not
  a char boundary

Root cause: branch selection by UTF-8 byte length, then fixed-offset
slicing. Fix is independent of all other probes; authorize as a focused
PR with regression tests for the inputs above plus invalid lengths and
non-hex ASCII.

### S04 — Guide ID collision via transaction: REPRODUCED (defect chain complete)

Command:
`cargo test -p vekta-core --test pre_m03_pilot_probe s04_guide_id_collision_transaction_outcome -- --exact --nocapture`

Observed chain, exactly as predicted from source:

1. Fixture rect created; document validates.
2. `CreateGuide` with `id` equal to the rect's `NodeId`:
   transaction returned `Ok(resulting_revision=2)`. Session revision
   advanced to 2 and the live document contains the colliding guide.
3. `session.document().validate()` →
   `Err(InvalidDocument("guide id ... duplicates another document id"))`.
4. `write_vekta_archive` of the probed document → same `Err`.

Conclusion: the transaction path commits a document the save path
rejects — an unsaveable dirty document with a recovery record already
produced. This is the concrete instance of the missing authoritative
validation boundary (Tier A, PR 3C scope).

### S08 — Clone / validate / apply timing: MEASURED (baseline established)

Command (release):
`cargo test --release -p vekta-core --test pre_m03_pilot_probe s08_clone_validate_apply_timing_1k_10k -- --exact --nocapture`
and the 100k variant filtered separately. Fixtures: flat rects on one
page, generated outside timed sections; 3 warm-up iterations each.

| Workload | n | clone p50 / p95 | validate p50 / p95 | session apply (rename) p50 / p95 |
| --- | --- | --- | --- | --- |
| 1,000 nodes | 100 | 0.124 ms / 0.194 ms | 0.601 ms / 0.885 ms | 0.363 ms / 0.561 ms |
| 10,000 nodes | 30 | 2.220 ms / 3.600 ms | 8.725 ms / 11.589 ms | 5.533 ms / 6.107 ms |
| 99,999 rects + 1 page = 100,000 nodes | 5 | 32.1 ms / 34.1 ms | 154.0 ms / 165.6 ms | not measured |

Notes and caveats:

- `MAX_DOCUMENT_NODES` counts total nodes including pages: a fixture of
  100,000 rects + 1 page validates-rejects as exceeding the maximum.
  The boundary-valid fixture is 99,999 rects + 1 page.
- The 100k row is n=5; its "p95" is indicative only, not a robust tail
  estimate.
- Session apply today includes whole-document clone + command apply +
  session finalization, but no `validate()`. Projected Option A cost
  (session apply + one validate pass; sums of p95s, not a measured
  combined run) is ≈1.4 ms at 1k and ≈17.7 ms at 10k — inside the
  provisional 10 ms / 50 ms budgets on this hardware, with roughly 3×
  headroom at 10k. At the 100k boundary the projection is ≈200 ms
  against the provisional 250 ms stress target, unproven at n=5.
- `validate()` costs ~3–5× a clone at every size (it builds several
  hash structures). It is the dominant added cost of Option A and the
  first optimization target if budgets tighten.
- PR 3A preflight cost is not in these numbers; the combined
  preflight+apply+validate stack still requires measurement during
  Track A (Round 4 wound 1, partially discharged: clone/validate/apply
  components are now measured).

## Remaining Track A probes

S02, S03, S05–S07, S09–S12, S17: NOT RUN. Track B (S13–S16): NOT RUN.
No production code was modified by the pilot.
