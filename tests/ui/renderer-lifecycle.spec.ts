import { drawRectangle, expect, getRevisionNumber, test } from "./fixtures";

// Renderer lifecycle: forced device loss while completely idle (no
// pointer movement, edits, or resizes after the trigger) must be
// detected via the event-driven notification path and recover within
// the existing bounds (one reattach, then CPU fallback) with document
// state preserved. Requires the fault-injection WASM build staged by
// CI/manual staging (same as the device-loss test in
// editor-workflows.spec.ts); with a real or SwiftShader adapter the
// GPU backend is active, otherwise the test skips. Where the test-hook
// build exposes engine counters, device replacement is asserted
// directly (created increments, live returns to the backend-implied
// count); otherwise assertions fall back to backend visibility.
test.describe("renderer lifecycle", () => {
  test("idle forced device loss recovers without further input", async ({ editorPage: page }) => {
    test.setTimeout(180_000);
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

    const readCounts = () =>
      page.evaluate(() => {
        const eng = (
          window as unknown as {
            __vektaEngine?: { gpu_device_lifecycle_counts: () => string };
          }
        ).__vektaEngine;
        return eng
          ? (JSON.parse(eng.gpu_device_lifecycle_counts()) as {
              created: number;
              attached: number;
              destroyed: number;
              live: number;
            })
          : null;
      });
    const countsBefore = await readCounts();
    if (countsBefore) {
      expect(countsBefore.live).toBe(1);
    }

    // Loss #1 while idle: detection + bounded reattach must happen
    // with no further input before the assertion polls. With counters
    // available, require proof of replacement: a NEW device was
    // created and exactly one is live afterwards.
    await page.keyboard.press("Control+Alt+Shift+L");
    await expect(page.getByRole("button", { name: "vello_gpu" })).toBeVisible({ timeout: 20_000 });
    if (countsBefore) {
      await expect
        .poll(
          async () => {
            const c = await readCounts();
            return c !== null && c.created > countsBefore.created && c.live === 1;
          },
          { timeout: 20_000 },
        )
        .toBe(true);
    }
    // Settle idle, then loss #2 must land on CPU fallback, still with
    // no pointer/resize interaction in between, leaving zero live
    // Vekta-owned GPU devices.
    await page.waitForTimeout(1_500);
    await page.keyboard.press("Control+Alt+Shift+L");
    await expect(page.getByRole("button", { name: /vello_cpu/ })).toBeVisible({ timeout: 20_000 });
    if (countsBefore) {
      await expect.poll(async () => (await readCounts())?.live, { timeout: 20_000 }).toBe(0);
    }

    expect(await getRevisionNumber(page)).toBe(revision);

    // Intentional teardown must not trigger recovery: manually retry
    // GPU, then manually switch back to CPU and confirm it stays on
    // CPU (no stale Destroyed callback resurrects recovery), with
    // document state preserved throughout.
    await page.getByRole("button", { name: /vello_cpu/ }).click();
    await expect(page.getByRole("button", { name: "vello_gpu" })).toBeVisible({ timeout: 20_000 });
    await page.getByRole("button", { name: "vello_gpu" }).click();
    await expect(page.getByRole("button", { name: /vello_cpu/ })).toBeVisible({ timeout: 20_000 });
    await page.waitForTimeout(2_000);
    await expect(page.getByRole("button", { name: /vello_cpu/ })).toBeVisible();
    expect(await getRevisionNumber(page)).toBe(revision);
  });
});
