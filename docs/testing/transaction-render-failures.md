# Committed mutations and render failures

The WASM engine records each committed mutation and its recovery journal entry
before requesting a repaint. It exposes the resulting revision, transaction
summary, journal record, and any render error through
`take_mutation_outcome_json()`. UI handlers refresh authoritative state and flush
the journal for every committed outcome, including outcomes with a render error;
the error remains visible to the user.

The focused regression injects a paint failure after commit, checks the single
revision/undo/journal change, retries painting without reapplying the edit, and
then verifies Undo remains available:

```powershell
cargo test -p vekta-wasm committed_mutation_survives_render_failure
```
