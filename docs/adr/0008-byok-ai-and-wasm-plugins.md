# ADR-0008: BYOK AI Agent, Local MCP Server & WASM Plugin Sandbox

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
Vekta needs deep AI-assisted design and third-party extensibility while remaining fully offline/BYOK with zero Vekta-operated backends or vendor lock-in, working uniformly on Windows and Web.

## Decision
- **BYOK AI Agent (`vekta-ai`)**:
  - Support OpenAI, Anthropic, Gemini, OpenRouter, custom OpenAI-compatible endpoints, and local Ollama/LM Studio directly from the client (no Vekta CORS proxy).
  - Grant full **Command Bus** tool access with atomic undoable transactions, default **Preview / Approve** staging, and a **vision feedback loop** (`render_region_to_png`).
  - Store keys in **Windows Credential Manager (`keyring`)** on desktop and **session-only memory** (or opt-in passphrase-encrypted `localStorage`) on Web.
- **Desktop MCP Server (`vekta-mcp`)**: Expose the same Command Bus + snapshot tools locally (`stdio` / loopback `127.0.0.1` with ephemeral token) so external AI clients can drive Vekta.
- **Plugin Runtime (`vekta-plugin`)**: Use a uniform **WebAssembly (WASM)** sandbox across Windows and Web with explicit capability manifests, fuel/memory limits, and undo-grouped edits.

## Consequences
- Positive: Language-agnostic plugins, secure sandbox, complete AI parity with human editing, zero server cost or privacy risk.
- Negative: Browser CORS restrictions limit which remote AI providers Web users can call directly without a local/CORS-enabled endpoint.
