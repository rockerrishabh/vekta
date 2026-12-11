import {
  drawRectangle,
  expect,
  getCanvasBox,
  getCanvasCursorStyle,
  getLayerOrder,
  test,
} from "./fixtures";

test.describe("keyboard ownership", () => {
  test("Space activates a focused button instead of canvas pan", async ({ editorPage: page }) => {
    await drawRectangle(page, { xFrac: 0.35, yFrac: 0.35, wFrac: 0.2, hFrac: 0.18 });
    expect(await getLayerOrder(page)).toContain("Rectangle 1");

    const undo = page.getByRole("button", { name: "Undo", exact: true });
    await expect(undo).toBeEnabled();
    await undo.focus();
    await page.keyboard.press("Space");

    // Button activation (undo) ran; the rect is gone.
    await expect(undo).toBeDisabled();
    expect(await getLayerOrder(page)).not.toContain("Rectangle 1");
  });

  test("Space on the canvas engages pan (grab cursor)", async ({ editorPage: page }) => {
    await drawRectangle(page, { xFrac: 0.35, yFrac: 0.35, wFrac: 0.2, hFrac: 0.18 });
    await page.locator('canvas[aria-label="Editor canvas"]').focus();
    await page.keyboard.down("Space");
    await expect.poll(() => getCanvasCursorStyle(page)).toContain("grab");
    await page.keyboard.up("Space");
    await expect.poll(() => getCanvasCursorStyle(page)).not.toContain("grab");
  });

  test("context menu supports arrow navigation and Escape dismissal", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.35, yFrac: 0.35, wFrac: 0.2, hFrac: 0.18 });
    const box = await getCanvasBox(page);
    await page.mouse.click(box.x + box.width * 0.45, box.y + box.height * 0.44, {
      button: "right",
    });
    const menu = page.locator("[data-editor-context-menu]");
    await expect(menu).toBeVisible();

    const activeText = () =>
      page.evaluate(() => (document.activeElement?.textContent ?? "").trim());
    // Opening the menu focuses the first enabled item.
    await expect.poll(activeText).toContain("Duplicate");
    // ArrowDown skips the disabled Group item (single selection).
    await page.keyboard.press("ArrowDown");
    await expect.poll(activeText).toContain("Ungroup");
    await page.keyboard.press("ArrowUp");
    await expect.poll(activeText).toContain("Duplicate");

    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
  });

  test("deleting the focused layer row restores focus to a surviving row", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    const names = await getLayerOrder(page);
    expect(names).toContain("Rectangle 1");
    expect(names).toContain("Rectangle 2");

    const row = page.locator('[data-layer-name="Rectangle 1"]');
    await row.click();
    const focusedId = await row.evaluate((el) => el.id);
    expect(focusedId).toContain("layer-row-");

    await page.keyboard.press("Delete");
    await expect.poll(async () => getLayerOrder(page)).not.toContain("Rectangle 1");

    const activeId = await page.evaluate(() => document.activeElement?.id ?? "");
    expect(activeId).toMatch(/^layer-row-/);
    expect(activeId).not.toBe(focusedId);
  });
});
