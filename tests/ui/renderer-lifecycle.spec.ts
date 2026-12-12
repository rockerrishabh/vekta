import { drawRectangle, expect, getRevisionNumber, test } from "./fixtures";

// Renderer lifecycle: forced device loss while completely idle (no
// pointer movement, edits, or resizes after the trigger) must be
// detected via the event-driven notification path and recover within
// the existing bounds (one reattach, then CPU fallback) with document
// state preserved. Requires the fault-injection WASM build staged by
// CI/manual staging (same as the device-loss test in
// editor-workflows.spec.ts); with a real or SwiftShader adapter the
// GPU backend is active, otherwise the test skips.
test.describe("renderer lifecycle", () => {
  test("idle forced device loss recovers without further input", async ({ editorPage: page }) => {
    test.setTimeout(120_000);
    await page.goto("/?renderer=gpu");
    await expect(page.getByRole("button", { name: /vello_(gpu|cpu)/ })).toBeVisible({
      timeout: 20_000,
    });
    const gpuActive = (await page.getByRole("button", { name: "vello_gpu" }).count()) === 1;
    test.skip(!gpuActive, "WebGPU unavailable here; covered by headed runs");

    const drawn = await drawRectangle(page, {
      xFrac: 0.35,
      yFrac: 0.35,
      wFrac: 0.2,
      hFrac: 0.18,
    });
    expect(drawn.centerX).toBeGreaterThan(0);
    const revision = await getRevisionNumber(page);

    // Loss #1 while idle: detection + bounded reattach must happen
    // with no further input before the assertion polls.
    await page.keyboard.press("Control+Alt+Shift+L");
    await expect(page.getByRole("button", { name: "vello_gpu" })).toBeVisible({ timeout: 20_000 });
    // Settle idle, then loss #2 must land on CPU fallback, still with
    // no pointer/resize interaction in between.
    await page.waitForTimeout(1_500);
    await page.keyboard.press("Control+Alt+Shift+L");
    await expect(page.getByRole("button", { name: /vello_cpu/ })).toBeVisible({ timeout: 20_000 });

    expect(await getRevisionNumber(page)).toBe(revision);
  });
});
