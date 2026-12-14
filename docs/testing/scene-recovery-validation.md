# Scene and recovery validation

The shared Rust document validator runs before archive v1 migration completes, v2
archive activation, WASM document replacement, native recovery writes, and
recovery-session activation.

It rejects invalid identifiers and references, multiple or missing owners,
unreachable nodes, cycles, duplicate page or guide IDs, non-finite geometry,
unsupported schemas, and scenes exceeding 100,000 nodes or 256 hierarchy levels.
Archives and recovery inputs are size-bounded; recovery snapshots also validate
metadata, history limits, transaction identities, inverse actions, and undo/redo
history against the historical document states. Journal records must form a
valid revision chain and are replayed before the recovered session is activated.

Invalid WASM document or recovery input leaves the active document unchanged.
Invalid native recovery is quarantined for inspection and reported at startup
when no other healthy recovery session is available. A healthy recovery can
still be offered when a separate corrupt entry is quarantined.

Focused regression coverage:

```powershell
cargo test -p vekta-core -p vekta-wasm -p vekta-desktop
```

The suite includes v1/v2 archive compatibility, malformed scene rejection,
deleted/reparented undo history, corrupted inverses, gapped journals, and
preservation of the active document and quarantined recovery source.

## Save fingerprint fencing: guarantee boundary (M02.9 P6)

Native fenced save is **detection, not prevention**. The sequence
(pre-write fingerprint check, temp-file write, post-write fingerprint
must match the temp file) detects an external change before the write
and detects a mismatch after it, reporting the document unsaved. It is
**not** an atomic compare-and-swap against arbitrary external writers:
no lock is held over files Vekta does not own, so an external writer
racing between the pre-write check and the rename can still lose or be
overwritten, with post-write verification reporting the mismatch after
the fact. Browser File System Access saves have the analogous boundary
(size + lastModified fingerprint captured at open/save; permission and
handle semantics per `phase3w-web-support.md`). Do not describe either
path as CAS.

Document switches retire the previous document's recovery only after
the new document has loaded and its session has activated (M02.9 P6,
Finding 9), via native after-switch retirement that preserves the
successor's active metadata; a failed load or activation therefore
leaves the previous recovery evidence intact.
