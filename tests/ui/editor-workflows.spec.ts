import {
  countCanvasColorPixels,
  drawRectangle,
  expect,
  getCanvasBox,
  getCanvasCursorStyle,
  getCanvasDataUrl,
  getRevisionNumber,
  sampleCanvasPixelAtClient,
  test,
} from "./fixtures";

const DEFAULT_BLUE: [number, number, number] = [59, 130, 246];
const WHITE_PAGE: [number, number, number] = [255, 255, 255];

test.describe("Vekta Studio core UI workflows", () => {
  test("draw, select through Layers, undo, and redo stay in sync", async ({ editorPage: page }) => {
    const { centerX, centerY } = await drawRectangle(page, {
      xFrac: 0.35,
      yFrac: 0.35,
      wFrac: 0.2,
      hFrac: 0.18,
    });

    const layerBtn = page.getByRole("button", { name: "Rectangle 1", exact: true });
    await expect(layerBtn).toBeVisible();
    await expect(page.getByLabel("Layer name")).toHaveValue("Rectangle 1");

    const pixelDrawn = await sampleCanvasPixelAtClient(page, centerX, centerY);
    expect(Math.abs(pixelDrawn[0] - DEFAULT_BLUE[0])).toBeLessThanOrEqual(8);
    expect(Math.abs(pixelDrawn[1] - DEFAULT_BLUE[1])).toBeLessThanOrEqual(8);
    expect(Math.abs(pixelDrawn[2] - DEFAULT_BLUE[2])).toBeLessThanOrEqual(8);

    // Deselect on empty pasteboard/page edge, then re-select via Layers panel.
    const box = await getCanvasBox(page);
    await page.mouse.click(box.x + box.width * 0.25, box.y + box.height * 0.25);
    await expect(page.getByLabel("Page name")).toBeVisible();

    await layerBtn.click();
    await expect(page.getByLabel("Layer name")).toHaveValue("Rectangle 1");

    // Undo removes shape across canvas, Layers, and Inspector.
    await page.getByRole("button", { name: "Undo" }).click();
    await expect(layerBtn).toBeHidden();
    await expect(page.getByLabel("Page name")).toBeVisible();
    const pixelAfterUndo = await sampleCanvasPixelAtClient(page, centerX, centerY);
    expect(pixelAfterUndo.slice(0, 3)).toEqual(WHITE_PAGE);

    // Redo restores shape across canvas, Layers, and Inspector.
    await page.keyboard.press("Control+Shift+z");
    await expect(layerBtn).toBeVisible();
    await layerBtn.click();
    await expect(page.getByLabel("Layer name")).toHaveValue("Rectangle 1");
    const pixelAfterRedo = await sampleCanvasPixelAtClient(page, centerX, centerY);
    expect(Math.abs(pixelAfterRedo[0] - DEFAULT_BLUE[0])).toBeLessThanOrEqual(8);
    expect(Math.abs(pixelAfterRedo[1] - DEFAULT_BLUE[1])).toBeLessThanOrEqual(8);
    expect(Math.abs(pixelAfterRedo[2] - DEFAULT_BLUE[2])).toBeLessThanOrEqual(8);
  });

  test("inspector keyboard editing previews live, preserves X precision across Tab/Undo, cancels on Escape, and never double-commits on Enter+blur", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, {
      xFrac: 0.35,
      yFrac: 0.35,
      wFrac: 0.14,
      hFrac: 0.14,
    });

    const xInput = page.getByLabel("X", { exact: true });
    const wInput = page.getByLabel("W", { exact: true });
    const hInput = page.getByLabel("H", { exact: true });

    // Set X to exact sub-pixel value 10.1234.
    await xInput.click();
    await xInput.fill("10.1234");
    await xInput.press("Enter");
    await expect(xInput).toHaveValue("10.1234");

    const initialW = await wInput.inputValue();
    const revBeforePreview = await getRevisionNumber(page);
    const blueCountBefore = await countCanvasColorPixels(page, DEFAULT_BLUE);
    const snapshotBefore = await getCanvasDataUrl(page);

    // Typing Width renders live preview on canvas BEFORE any commit (revision stays unchanged).
    await wInput.click();
    await page.keyboard.press("Control+a");
    await page.keyboard.type("320");
    await expect(wInput).toHaveValue("320");
    expect(await getRevisionNumber(page)).toBe(revBeforePreview);
    await expect
      .poll(() => countCanvasColorPixels(page, DEFAULT_BLUE))
      .toBeGreaterThan(blueCountBefore + 500);

    // Pressing Escape cancels transient preview and restores exact committed canvas & field.
    await wInput.press("Escape");
    await expect(wInput).toHaveValue(initialW);
    expect(await getRevisionNumber(page)).toBe(revBeforePreview);
    await expect.poll(() => getCanvasDataUrl(page)).toBe(snapshotBefore);

    // Edit Width again and commit via Tab: focus lands on Height, X retains 10.1234, 1 undo restores only Width.
    await wInput.click();
    await page.keyboard.press("Control+a");
    await page.keyboard.type("300");
    await expect
      .poll(() => countCanvasColorPixels(page, DEFAULT_BLUE))
      .toBeGreaterThan(blueCountBefore + 500);
    await wInput.press("Tab");

    await expect(hInput).toBeFocused();
    await expect(xInput).toHaveValue("10.1234");
    await expect(wInput).toHaveValue("300");
    const revAfterTab = await getRevisionNumber(page);
    expect(revAfterTab).toBe(revBeforePreview + 1);

    await page.getByRole("button", { name: "Undo" }).click();
    await expect(wInput).toHaveValue(initialW);
    await expect(xInput).toHaveValue("10.1234");

    // Enter followed by blur must commit once, never twice.
    const revBeforeEnter = await getRevisionNumber(page);
    await wInput.click();
    await page.keyboard.press("Control+a");
    await page.keyboard.type("240");
    await wInput.press("Enter");
    const revAfterEnter = await getRevisionNumber(page);
    expect(revAfterEnter).toBe(revBeforeEnter + 1);

    // Click neutral header text to blur W cleanly without changing selection.
    await page.locator("header").getByText("Vekta", { exact: true }).click();
    await expect(wInput).not.toBeFocused();
    expect(await getRevisionNumber(page)).toBe(revAfterEnter);
  });

  test("adaptive cursor tracks surface contrast and stationary Space pan lifecycle", async ({
    editorPage: page,
  }) => {
    const { centerX, centerY } = await drawRectangle(page, {
      xFrac: 0.42,
      yFrac: 0.35,
      wFrac: 0.22,
      hFrac: 0.22,
    });

    // Make the rectangle very dark so hover flips contrast tone from dark (#09090B) to light (#FFFFFF).
    const fillHex = page.getByLabel("Fill hex");
    await fillHex.click();
    await fillHex.fill("#18181B");
    await fillHex.press("Enter");

    const box = await getCanvasBox(page);
    // Point on empty white page left of the dark rectangle (100% inside white page at default fit).
    const whiteX = box.x + box.width * 0.34;
    const whiteY = box.y + box.height * 0.25;

    // Click empty white page area so nothing is selected and Select tool is active over white paper.
    await page.mouse.click(whiteX, whiteY);
    await expect.poll(() => getCanvasCursorStyle(page)).toContain("%2309090B");
    expect(await getCanvasCursorStyle(page)).toMatch(/,\s*default$/);

    // Move onto dark rectangle -> canvas cursor adapts contrast to white SVG outline/fill.
    await page.mouse.move(centerX, centerY);
    await expect.poll(() => getCanvasCursorStyle(page)).toContain("%23FFFFFF");

    // Move back onto white page background and hold pointer stationary for Space-pan test.
    await page.mouse.move(whiteX, whiteY);
    await expect.poll(() => getCanvasCursorStyle(page)).toContain("%2309090B");

    await page.keyboard.down("Space");
    await expect.poll(() => getCanvasCursorStyle(page)).toMatch(/,\s*grab$/);

    await page.mouse.down();
    await expect.poll(() => getCanvasCursorStyle(page)).toMatch(/,\s*grabbing$/);

    await page.mouse.move(whiteX + 45, whiteY + 25, { steps: 3 });
    await page.mouse.up();
    await expect.poll(() => getCanvasCursorStyle(page)).toMatch(/,\s*grab$/);

    await page.keyboard.up("Space");
    await expect.poll(() => getCanvasCursorStyle(page)).toMatch(/,\s*default$/);
    expect(await getCanvasCursorStyle(page)).toContain("%2309090B");
  });

  test("multi-select shows Mixed fill, applies unified fill cleanly, and restores each shape color on single undo", async ({
    editorPage: page,
  }) => {
    const rect1 = await drawRectangle(page, {
      xFrac: 0.28,
      yFrac: 0.35,
      wFrac: 0.14,
      hFrac: 0.16,
    });
    const fillHex = page.getByLabel("Fill hex");
    await fillHex.click();
    await fillHex.fill("#EF4444");
    await fillHex.press("Enter");

    const rect2 = await drawRectangle(page, {
      xFrac: 0.56,
      yFrac: 0.35,
      wFrac: 0.14,
      hFrac: 0.16,
    });
    await fillHex.click();
    await fillHex.fill("#22C55E");
    await fillHex.press("Enter");

    // Shift-select Rectangle 1 through Layers so both shapes are selected.
    await page
      .getByRole("button", { name: "Rectangle 1", exact: true })
      .click({ modifiers: ["Shift"] });

    await expect(page.getByText("2 items selected")).toBeVisible();
    await expect(page.getByText("Mixed", { exact: true })).toBeVisible();
    await expect(fillHex).toHaveValue("");
    await expect(fillHex).toHaveAttribute("placeholder", "Mixed");

    // Preview unified fill, then commit with Enter.
    const revBefore = await getRevisionNumber(page);
    await fillHex.click();
    await fillHex.fill("#3B82F6");
    expect(await getRevisionNumber(page)).toBe(revBefore);

    await expect
      .poll(async () => {
        const p1 = await sampleCanvasPixelAtClient(page, rect1.centerX, rect1.centerY);
        const p2 = await sampleCanvasPixelAtClient(page, rect2.centerX, rect2.centerY);
        return (
          Math.abs(p1[0] - 59) <= 8 &&
          Math.abs(p1[1] - 130) <= 8 &&
          Math.abs(p2[0] - 59) <= 8 &&
          Math.abs(p2[1] - 130) <= 8
        );
      })
      .toBe(true);

    await fillHex.press("Enter");
    expect(await getRevisionNumber(page)).toBe(revBefore + 1);
    await expect(page.getByText("Mixed", { exact: true })).toBeHidden();

    // One undo restores each shape's distinct original color.
    await page.getByRole("button", { name: "Undo" }).click();
    await expect(page.getByText("Mixed", { exact: true })).toBeVisible();

    const p1After = await sampleCanvasPixelAtClient(page, rect1.centerX, rect1.centerY);
    const p2After = await sampleCanvasPixelAtClient(page, rect2.centerX, rect2.centerY);
    expect(Math.abs(p1After[0] - 239)).toBeLessThanOrEqual(8);
    expect(Math.abs(p1After[1] - 68)).toBeLessThanOrEqual(8);
    expect(Math.abs(p1After[2] - 68)).toBeLessThanOrEqual(8);

    expect(Math.abs(p2After[0] - 34)).toBeLessThanOrEqual(8);
    expect(Math.abs(p2After[1] - 197)).toBeLessThanOrEqual(8);
    expect(Math.abs(p2After[2] - 94)).toBeLessThanOrEqual(8);
  });
});
