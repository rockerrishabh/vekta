# System Architecture

The canonical architecture blueprint lives in the repository at [`docs/ARCHITECTURE.md`](https://github.com/rockerrishabh/vekta/blob/main/docs/ARCHITECTURE.md).

## Key Highlights
- Generational `SlotMap` scene graph + transactional **Command Bus** + inverse-delta undo/redo
- Linear-light internal color pipeline with **sRGB** and **Display P3** profiles
- Single-file **`.vekta`** ZIP archive (CBOR scene graph + SHA-256 content-addressed assets + JSON manifest); no `.fig` import/export
- Uniform **WASM** plugin sandbox across Windows & Web
- Strict crate isolation: only `vekta-ui` depends on `egui`; `vekta-render` owns all `wgpu` pipelines
