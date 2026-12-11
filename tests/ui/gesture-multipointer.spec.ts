import {
  drawRectangle,
  expect,
  getCanvasBox,
  getLayerOrder,
  getRevisionNumber,
  test,
} from "./fixtures";

test.describe("gesture pointer ownership", () => {
  test("a second pointer mid-drag does not reset or double-commit the gesture", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    const revisionBefore = await getRevisionNumber(page);
    const box = await getCanvasBox(page);
    const startX = box.x + box.width * 0.4;
    const startY = box.y + box.height * 0.39;

    await page.mouse.move(startX, startY);
    await page.mouse.down();
    await page.mouse.move(startX + 30, startY + 10);

    // Second (synthetic) pointer presses elsewhere mid-drag.
    await page.evaluate(
      ([cx, cy]) => {
        const canvas = document.querySelector('canvas[aria-label="Editor canvas"]');
        if (!(canvas instanceof HTMLCanvasElement)) throw new Error("canvas missing");
        canvas.dispatchEvent(
          new PointerEvent("pointerdown", {
            pointerId: 999,
            clientX: cx,
            clientY: cy,
            button: 0,
            bubbles: true,
            cancelable: true,
          }),
        );
      },
      [box.x + box.width * 0.7, box.y + box.height * 0.7],
    );

    await page.mouse.move(startX + 60, startY + 20);
    await page.mouse.up();

    // Exactly one drag commit from the real pointer; rect still present.
    expect(await getRevisionNumber(page)).toBe(revisionBefore + 1);
    expect(await getLayerOrder(page)).toContain("Rectangle 1");
    const xValue = await page
      .getByLabel("Layer name")
      .inputValue()
      .catch(() => "");
    expect(xValue).toBeTruthy();
  });

  test("Escape cancels a marquee without changing the selection", async ({ editorPage: page }) => {
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    const revision = await getRevisionNumber(page);
    const box = await getCanvasBox(page);

    // Start a marquee in empty canvas area, then Escape mid-gesture.
    await page.mouse.move(box.x + box.width * 0.05, box.y + box.height * 0.05);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.25, box.y + box.height * 0.25);
    await page.keyboard.press("Escape");
    await page.mouse.up();

    // Cancelled gesture: no commit, prior selection/state preserved.
    expect(await getRevisionNumber(page)).toBe(revision);
    expect(await getLayerOrder(page)).toContain("Rectangle 1");
  });
});
