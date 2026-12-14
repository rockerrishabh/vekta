import {
  drawRectangle,
  expect,
  getCanvasBox,
  getRevisionNumber,
  sampleCanvasPixelAtClient,
  test,
} from "./fixtures";

// Alpha.7 release blocker: fill/opacity flicker on reselect. A pending
// (previewed, uncommitted) opacity edit must resolve exactly once
// before any selection-driven render — never presenting the stale
// opaque fill — and reselecting must not add history beyond that one
// resolved edit. The deterministic rendered-frame proof lives in
// crates/vekta-wasm/tests/inspector_preview_selection_acceptance.rs;
// this spec covers the end-to-end UI ordering and values.
async function centerPixel(
  page: import("@playwright/test").Page,
  xFrac: number,
  yFrac: number,
): Promise<[number, number, number, number]> {
  const box = await getCanvasBox(page);
  return sampleCanvasPixelAtClient(page, box.x + xFrac * box.width, box.y + yFrac * box.height);
}

test.describe("fill opacity and selection", () => {
  test("reported sequence: color, opacity, reselect same layer", async ({ editorPage: page }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.24, hFrac: 0.2 });
    const afterDraw = await getRevisionNumber(page);

    // Change fill color via hex + Enter (one commit).
    await page.getByLabel("Fill hex").fill("#2563EB");
    await page.keyboard.press("Enter");
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 1);

    // Reduce opacity: preview only, no commit yet.
    await page.getByLabel("Fill opacity percent").fill("50");
    expect(await getRevisionNumber(page)).toBe(afterDraw + 1);
    const previewPixel = await centerPixel(page, 0.42, 0.4);
    // Faded toward the light canvas background, not the opaque fill.
    expect(previewPixel[0]).toBeGreaterThan(120);

    // Reselect the same layer in the Layers panel: the pending opacity
    // resolves as exactly one more transaction, values preserved.
    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 2);
    // Hex field shows 8-digit RGBA while alpha < 100% (80 = 50%).
    await expect(page.getByLabel("Fill hex")).toHaveValue("#2563EB80");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("50");
    const resolvedPixel = await centerPixel(page, 0.42, 0.4);
    expect(resolvedPixel[0]).toBeGreaterThan(120);
    expect(resolvedPixel[2]).toBeLessThan(235);

    // Reselecting again mutates no history.
    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 2);
  });

  test("canvas reselect resolves pending opacity once", async ({ editorPage: page }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.24, hFrac: 0.2 });
    const afterDraw = await getRevisionNumber(page);
    await page.getByLabel("Fill opacity percent").fill("25");
    expect(await getRevisionNumber(page)).toBe(afterDraw);

    const box = await getCanvasBox(page);
    await page.mouse.click(box.x + 0.42 * box.width, box.y + 0.4 * box.height);
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 1);
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("25");
  });

  test("Escape cancels a pending opacity edit without history", async ({ editorPage: page }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.24, hFrac: 0.2 });
    const afterDraw = await getRevisionNumber(page);
    await page.getByLabel("Fill opacity percent").fill("10");
    await page.keyboard.press("Escape");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("100");
    expect(await getRevisionNumber(page)).toBe(afterDraw);
  });

  test("switching layers resolves pending edit on the original layer", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.25, yFrac: 0.3, wFrac: 0.18, hFrac: 0.18 });
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.18, hFrac: 0.18 });
    const afterDraws = await getRevisionNumber(page);

    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await page.getByLabel("Fill opacity percent").fill("40");
    expect(await getRevisionNumber(page)).toBe(afterDraws);

    await page.getByRole("button", { name: "Rectangle 2", exact: true }).click();
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraws + 1);

    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("40");
    expect(await getRevisionNumber(page)).toBe(afterDraws + 1);
  });

  test("rapid successive color and opacity edits undo/redo stepwise", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.24, hFrac: 0.2 });
    const afterDraw = await getRevisionNumber(page);

    await page.getByLabel("Fill hex").fill("#00AA44");
    await page.keyboard.press("Enter");
    await page.getByLabel("Fill opacity percent").fill("30");
    await page.keyboard.press("Enter");
    await page.getByLabel("Fill hex").fill("#AA4400");
    await page.keyboard.press("Enter");
    await page.getByLabel("Fill opacity percent").fill("80");
    await page.keyboard.press("Enter");
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 4);
    // 8-digit RGBA hex while alpha < 100% (CC = 80%, 4D = 30%).
    await expect(page.getByLabel("Fill hex")).toHaveValue("#AA4400CC");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("80");

    // One undo steps back only the last opacity edit (RGBA preserved).
    // Click the layer row first: while the alpha input is focused,
    // Ctrl+Z belongs to native text undo, not the app (keyboard
    // ownership); the row click also re-verifies reselect adds nothing.
    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    expect(await getRevisionNumber(page)).toBe(afterDraw + 4);
    await page.keyboard.press("Control+z");
    await expect(page.getByLabel("Fill hex")).toHaveValue("#AA44004D");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("30");

    await page.keyboard.press("Control+y");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("80");
  });

  // M02.9 P7 residual (Finding 6): rapid reselect while native picker
  // `input` events are still previewing (picker not yet closed, no
  // `change` commit). The pending picker color must resolve exactly
  // once through the selection path — not be lost, not commit twice.
  test("reselect during picker input resolves the previewed color once", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.24, hFrac: 0.2 });
    const afterDraw = await getRevisionNumber(page);

    const picker = page.getByLabel("Fill color picker");
    await picker.evaluate((el, v) => {
      const input = el as HTMLInputElement;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(input, v);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    }, "#00ff00");
    // Preview only: no commit while the picker is still "open".
    expect(await getRevisionNumber(page)).toBe(afterDraw);

    // Reselect the same layer mid-picker-input: the preview resolves as
    // exactly one transaction with the picked color.
    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 1);
    await expect(page.getByLabel("Fill hex")).toHaveValue("#00FF00");
    const pixel = await centerPixel(page, 0.42, 0.4);
    expect(pixel[1]).toBeGreaterThan(pixel[0]);
    expect(pixel[1]).toBeGreaterThan(pixel[2]);

    // A late picker `change` after the selection resolve must not
    // double-commit the same color.
    await picker.evaluate((el) => {
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(await getRevisionNumber(page)).toBe(afterDraw + 1);
  });

  // M02.9 P7 residual (Finding 6): cross-field editing reached by
  // programmatic focus (hex typed, then alpha focused without an
  // Enter/blur commit in between). Blur commits the hex edit as its
  // own step at the committed alpha; the alpha edit then commits
  // separately. End values must be exact and undo must step back
  // through each field's edit — no merged, lost, or stale-alpha steps.
  test("programmatic cross-field focus commits hex then alpha stepwise", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.24, hFrac: 0.2 });
    const afterDraw = await getRevisionNumber(page);

    await page.getByLabel("Fill hex").fill("#00AA44");
    expect(await getRevisionNumber(page)).toBe(afterDraw);

    // Programmatic focus (no keyboard Enter): hex blur commits hex only.
    await page
      .getByLabel("Fill opacity percent")
      .evaluate((el) => (el as HTMLInputElement).focus());
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 1);
    await expect(page.getByLabel("Fill hex")).toHaveValue("#00AA44");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("100");

    await page.getByLabel("Fill opacity percent").fill("30");
    await page.keyboard.press("Enter");
    await expect.poll(() => getRevisionNumber(page)).toBe(afterDraw + 2);
    await expect(page.getByLabel("Fill hex")).toHaveValue("#00AA444D");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("30");

    // Undo steps back through alpha first, then hex. Click the layer row
    // first: while the alpha input is focused, Ctrl+Z is native text
    // undo, not the app (keyboard ownership).
    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await page.keyboard.press("Control+z");
    await expect(page.getByLabel("Fill opacity percent")).toHaveValue("100");
    await expect(page.getByLabel("Fill hex")).toHaveValue("#00AA44");
    await page.keyboard.press("Control+z");
    await expect(page.getByLabel("Fill hex")).not.toHaveValue("#00AA44");
  });
});
