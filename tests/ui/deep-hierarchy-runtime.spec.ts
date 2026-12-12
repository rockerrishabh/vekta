import { expect, getCanvasBox, getLayerOrder, getRevisionNumber, test } from "./fixtures";

// WASM runtime spot check (M03 entry gate): drive the real engine in
// Chromium to the hierarchy depth limit via trusted pointer input and
// prove the boundary rejects atomically (revision and document state
// preserved) with the engine still responsive afterwards. The host
// test-suite covers the same invariant in Rust; this exercises the
// identical WASM build through the shipping UI path. Creation
// parents to the editing scope, so each level draws a frame and then
// double-clicks its Layers-panel label to enter its scope (the
// panel's onEnterScope path) before drawing the next.
// Tracing this multi-minute test adds recorder overhead without
// diagnostic value beyond the failure snapshot; disable here only.
// (Playwright requires test.use at the top level, not in a group.)
test.use({ trace: "off" });
test.describe("WASM runtime hierarchy spot check", () => {
  test("nested frames stop atomically at the depth limit", async ({ editorPage: page }) => {
    // 256 nested creations via trusted input; observed 2.7m idle but
    // >5m under machine load, so the budget is 10m (still bounded).
    test.setTimeout(600_000);
    const box = await getCanvasBox(page);
    const x0 = box.x + box.width * 0.3;
    const y0 = box.y + box.height * 0.3;
    const xEnd = box.x + box.width * 0.55;
    const yEnd = box.y + box.height * 0.53;

    let lastRevision = await getRevisionNumber(page);
    let accepted = 0;

    const drawNestedFrame = async () => {
      await page.getByRole("button", { name: "Frame Tool" }).click();
      await page.mouse.move(x0, y0);
      await page.mouse.down();
      await page.mouse.move(xEnd, yEnd, { steps: 2 });
      await page.mouse.up();
    };
    const enterScope = async (layerName: string) => {
      const entered = await page.evaluate((name) => {
        const labels = [...document.querySelectorAll("button[data-layer-label]")];
        const el = labels.find((b) => b.textContent.trim() === name);
        if (!el) return false;
        el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true }));
        return true;
      }, layerName);
      if (!entered) throw new Error(`layer label not found: ${layerName}`);
      await page.waitForTimeout(30);
    };

    for (let i = 0; i < 300; i++) {
      const namesBefore = new Set(await getLayerOrder(page));
      await drawNestedFrame();
      let advanced = true;
      try {
        await expect
          .poll(() => getRevisionNumber(page), { timeout: 5_000 })
          .toBeGreaterThan(lastRevision);
      } catch {
        advanced = false;
      }
      if (!advanced) {
        // Rejected at the limit: two further attempts must also leave
        // revision and document untouched (atomic rejection).
        await drawNestedFrame();
        await drawNestedFrame();
        expect(await getRevisionNumber(page)).toBe(lastRevision);
        break;
      }
      lastRevision = await getRevisionNumber(page);
      accepted++;
      const newName = (await getLayerOrder(page)).find((n) => !namesBefore.has(n));
      if (!newName) throw new Error("new frame layer not found after creation");
      await enterScope(newName);
    }

    // MAX_HIERARCHY_DEPTH is 256 in vekta-core; the page root may
    // consume one level, so accept 255..=256 nested frames.
    expect(accepted).toBeGreaterThanOrEqual(255);
    expect(accepted).toBeLessThanOrEqual(256);
    expect(await getLayerOrder(page)).toHaveLength(accepted);

    // Engine still responsive after hitting the boundary: exactly one
    // undo removes exactly one frame.
    await page.keyboard.press("Control+z");
    await expect.poll(() => getLayerOrder(page)).toHaveLength(accepted - 1);
  });
});
