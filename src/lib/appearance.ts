import type { RgbaColor } from "@/generated/editor-command";

/**
 * M02.9 appearance contract (P8 gate): frontend mirror of the
 * authoritative Rust core defaults in `crates/vekta-core/src/model.rs`.
 *
 * - `DEFAULT_FILL` mirrors `RgbaColor::DEFAULT_RECT_FILL` (59, 130, 246,
 *   opaque). This is the fallback solid when a node has no fill; it must
 *   never be maintained as an independent literal elsewhere.
 * - `DEFAULT_STROKE` mirrors `DEFAULT_STROKE`: the document model has no
 *   stroke attribute yet, so the default is no stroke.
 * - `DEFAULT_OPACITY_PERCENT` mirrors `DEFAULT_OPACITY_ALPHA` (255).
 * - `DEFAULT_CORNER_RADIUS` mirrors `DEFAULT_CORNER_RADIUS` (0).
 *
 * Consistency with the Rust values is enforced by
 * `tests/ui/appearance-contract.spec.ts`, which parses the Rust source.
 * Curated swatches (`CURATED_SWATCHES` in `color.ts`) and editor chrome
 * colors (guides, selection) are presentation choices, not document
 * appearance defaults, and are intentionally not part of this contract.
 */
export const DEFAULT_FILL: RgbaColor = { r: 59, g: 130, b: 246, a: 255 };

export const DEFAULT_STROKE: RgbaColor | null = null;

export const DEFAULT_OPACITY_PERCENT = 100;

export const DEFAULT_CORNER_RADIUS = 0;
