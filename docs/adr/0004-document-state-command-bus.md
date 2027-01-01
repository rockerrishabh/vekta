# ADR-0004: SlotMap Scene Graph, Command Bus & Inverse-Delta Undo

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
Vekta needs fast in-memory edits on 10k–100k+ node documents, atomic undo/redo, crash-recovery journaling, plugin sandboxing, and visual preview/approve workflows for the BYOK AI agent and MCP server.

## Decision
- Store document entities in generational arena maps (`slotmap`) with strongly typed IDs (`NodeId`, `PageId`, `StyleId`, `VariableId`, `ComponentId`, etc.) and an incremental spatial index (R-tree/BVH).
- Route **all** state mutations (UI tools, shortcuts, plugins, BYOK AI agent, MCP server) through a single **Transactional Command Bus**.
- Produce exact **Forward + Inverse Delta Patches** per transaction for undo/redo, AI rollback/preview, and sequential crash-recovery journaling.

## Consequences
- Positive: O(1) ID validation, no `Rc<RefCell<...>>` cycles, tiny undo memory footprint, unified contract across human/plugin/AI actors.
- Negative: Every new mutable property or command must carefully define and test its inverse patch (property-based round-trip tests recommended).
