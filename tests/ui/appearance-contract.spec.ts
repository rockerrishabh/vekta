import { readFileSync } from "node:fs";
import { join } from "node:path";

import { expect, test } from "@playwright/test";

import {
  DEFAULT_CORNER_RADIUS,
  DEFAULT_FILL,
  DEFAULT_OPACITY_PERCENT,
  DEFAULT_STROKE,
} from "../../src/lib/appearance";

// M02.9 appearance contract (P8 gate): the Rust core in
// `crates/vekta-core/src/model.rs` is the authoritative source for
// document appearance defaults. This spec parses the Rust constants and
// fails on any drift from the frontend mirror, and proves the semantic
// default literal is not independently maintained in InspectorPanel.

const modelRs = readFileSync(
  join(process.cwd(), "crates/vekta-core/src/model.rs"),
  "utf8",
);
const inspectorTsx = readFileSync(
  join(process.cwd(), "src/components/InspectorPanel.tsx"),
  "utf8",
);

test("frontend appearance defaults mirror the Rust core contract", () => {
  const fill = modelRs.match(/DEFAULT_RECT_FILL[^=]*=\s*Self::rgb\((\d+),\s*(\d+),\s*(\d+)\)/);
  expect(fill, "DEFAULT_RECT_FILL not found in model.rs").not.toBeNull();
  expect(DEFAULT_FILL).toEqual({
    r: Number(fill![1]),
    g: Number(fill![2]),
    b: Number(fill![3]),
    a: 255,
  });

  const opacity = modelRs.match(/pub const DEFAULT_OPACITY_ALPHA: u8 = (\d+);/);
  expect(opacity, "DEFAULT_OPACITY_ALPHA not found in model.rs").not.toBeNull();
  expect(DEFAULT_OPACITY_PERCENT).toBe(Math.round((Number(opacity![1]) / 255) * 100));

  expect(modelRs).toContain("pub const DEFAULT_STROKE: Option<RgbaColor> = None;");
  expect(DEFAULT_STROKE).toBeNull();

  const radius = modelRs.match(/pub const DEFAULT_CORNER_RADIUS: f64 = ([\d.]+);/);
  expect(radius, "DEFAULT_CORNER_RADIUS not found in model.rs").not.toBeNull();
  expect(DEFAULT_CORNER_RADIUS).toBe(Number(radius![1]));
});

test("InspectorPanel does not maintain an independent default fill literal", () => {
  expect(inspectorTsx).not.toMatch(/\{\s*r:\s*59,\s*g:\s*130,\s*b:\s*246/);
  expect(inspectorTsx).toContain("DEFAULT_FILL");
});
