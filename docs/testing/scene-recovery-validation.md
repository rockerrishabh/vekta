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
