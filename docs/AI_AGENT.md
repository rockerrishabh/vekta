# BYOK AI Design Agent & Local MCP Server

Vekta treats AI as a **local, user-controlled collaborator** with full, structured access to the document model — never through a Vekta-operated cloud server or proxy.

---

## 1. Core Design Principles

- **Bring Your Own Key (BYOK)**: Zero Vekta subscriptions, zero hidden API endpoints, zero telemetry.
- **Same Contract as Humans**: The agent never mutates `SlotMap` memory directly; it executes **Command Bus transactions** identically to UI tools, shortcuts, and plugins.
- **Reversible & Safe**: Every AI run executes as a labeled atomic transaction with optional **Preview / Approve** visual inspection before committing.
- **Vision-Aware**: The agent can request rendered PNG snapshots of any frame or selection to inspect spacing, alignment, contrast, truncation, and aesthetics — then self-correct.
- **Open to External Agents**: Desktop builds include an optional **local MCP server** (`vekta-mcp`) so external agents (e.g., Claude, Cursor, Antigravity) can drive an open Vekta document.

---

## 2. Supported Providers & Transport

| Provider Type | Examples | Desktop (Windows/Linux/macOS) | Web (WASM) |
| :--- | :--- | :--- | :--- |
| **Native Adapters** | OpenAI, Anthropic, Google Gemini | Direct HTTPS | Direct `fetch` (for CORS-enabled APIs / browser headers) |
| **Aggregators** | OpenRouter | Direct HTTPS | Direct `fetch` (CORS-enabled) |
| **OpenAI-Compatible** | Any user-supplied base URL (vLLM, LiteLLM, Azure, Groq, etc.) | Direct HTTPS | Direct `fetch` (endpoint must allow CORS) |
| **Fully Offline Local** | Ollama, LM Studio, llama.cpp server | Direct `http://localhost:...` | Works if user enables CORS on local server |

> [!NOTE]
> Vekta does **not** operate a CORS proxy. For browser users targeting providers that block browser CORS, the Web UI clearly surfaces which providers work directly from the browser (e.g., OpenRouter, Gemini, Anthropic direct-browser option, CORS-enabled local Ollama) and recommends the Windows desktop app or the user's own local endpoint otherwise.

---

## 3. Secret & API Key Storage

| Platform | Storage Mechanism | Security Notes |
| :--- | :--- | :--- |
| **Windows Desktop** | Windows Credential Manager via `keyring` crate (later macOS Keychain / Linux Secret Service) | Never written to `.vekta` files, logs, or plaintext config |
| **Web (WASM)** | **Session-only memory** (default) | Cleared on tab close |
| **Web (Opt-In Persist)** | Passphrase-derived encrypted `localStorage` (AES-GCM + PBKDF2/Argon2) | Explicit warning that browser storage is less isolated than OS keychain |

Keys are **never** sent anywhere except the provider base URL configured by the user.

---

## 4. Agent Tool-Calling Surface (Command Bus Mirror)

Every tool exposed to the built-in BYOK agent **and** to `vekta-mcp` maps 1:1 to typed Command Bus schemas generated from `vekta-core`:

### 4.1 Read & Inspection Tools
- `get_document_summary()` — pages, top-level frames, color profile, active selection, styles/variable collection counts
- `get_selection()` / `get_node(node_id, depth)` — structured JSON subtree with layout, paints, strokes, effects, typography, component props
- `find_nodes(query)` — filter by name, type, fill/stroke color, font, component, text content, bounds
- `list_styles()` / `list_components()` / `list_variables()` / `list_flows()`
- `measure_distance(node_a, node_b)` / `check_contrast(fg, bg)` — WCAG AA/AAA contrast validation
- `export_code(node_id, target)` — CSS, Tailwind, SVG, React/JSX, SwiftUI, Kotlin

### 4.2 Authoring & Mutation Tools (Atomic Undoable)
- `begin_transaction(label)` / `commit_transaction()` / `rollback_transaction()`
- `create_frame` / `create_shape` / `create_text` / `create_vector_network` / `create_section` / `create_sticky`
- `update_nodes(patches)` — transform, sizing, fills, strokes, effects (incl. progressive blur, glass, noise), blend modes, opacity, corner radius/smoothing, text/spans/variable fonts
- `configure_auto_layout(node_id, config)` — Flex or Grid Auto Layout + child Hug/Fill/Fixed/min/max/span
- `apply_boolean_op(op, node_ids)` / `outline_stroke(node_id)` / `set_mask(node_id, mode)`
- `create_style` / `apply_style` / `create_component` / `create_variant_set` / `instantiate_component` / `configure_slot`
- `create_variable_collection` / `set_variable_mode` / `bind_variable`
- `set_prototype_interaction(node_id, trigger, actions, transition)`
- `reparent_nodes` / `delete_nodes` / `duplicate_nodes` / `batch_rename`
- `run_plugin_command(plugin_id, command, args)` (optional, requires user opt-in)

### 4.3 Vision Feedback Loop Tools
- `capture_snapshot(target: NodeId | Selection | Viewport, scale, max_dim_px)` → returns a rendered PNG via `RenderBackend::render_region_to_png` (downscaled cleanly to stay token-efficient).
- **Recommended agent loop**:
  1. Inspect scene graph + existing styles/variables.
  2. Plan & apply mutations inside a named transaction.
  3. Call `capture_snapshot` on modified frames.
  4. Visually inspect alignment, overflow, text clipping, contrast, hierarchy, and aesthetic polish.
  5. Apply targeted refinement patches & re-snapshot if needed (bounded max iterations).
  6. Present summary + visual diff for **Approve / Undo**.

---

## 5. Safety, Preview & Budget Controls

- **Execution Modes** (user toggle per chat/session):
  - **Ask / Preview Mode** (default): changes stage visually with highlighted modified bounds and an **Apply / Discard** bar; discard executes exact inverse patches.
  - **Direct Mode**: commits immediately as a single labeled undo group (`AI: <short summary>`), reversible with one `Ctrl+Z` / `Cmd+Z`.
- **Iteration & Token Guardrails**: configurable max tool steps per turn, max vision snapshots per turn, and clear streaming cost/token readout when reported by the provider.
- **Data Privacy Warning**: before sending the first snapshot or document subtree to a remote provider, display a clear one-time notice stating what leaves the device (local Ollama/LM Studio bypasses this warning).
- **Prompt Injection Awareness**: text inside imported SVGs or untrusted `.vekta` documents is wrapped as untrusted data blocks when supplied to the agent.

---

## 6. Local Desktop MCP Server (`vekta-mcp`)

- Ships alongside `vekta-app-desktop` (disabled until explicitly toggled on in Settings).
- **Transports**:
  - `stdio` mode (launched by an MCP client connected to a running Vekta instance via local IPC/named pipe)
  - Optional loopback-only HTTP/SSE (`127.0.0.1` only, ephemeral token auth generated per session — never bound to `0.0.0.0`)
- Exposes the exact same read, mutation, transaction, and `capture_snapshot` tools listed in Section 4.
- Supports both **headless CLI mode** (`vekta-mcp --file design.vekta`) for automated pipelines and **live editor attach mode** so you watch external agents build on the canvas in real time.
