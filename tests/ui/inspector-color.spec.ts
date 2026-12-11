import { countCanvasColorPixels, drawRectangle, expect, getRevisionNumber, test } from "./fixtures";

test.describe("inspector color editing", () => {
  test("picker input previews without committing; picker close commits exactly once", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, { xFrac: 0.35, yFrac: 0.35, wFrac: 0.2, hFrac: 0.18 });
    const revisionAfterDraw = await getRevisionNumber(page);

    const picker = page.getByLabel("Fill color picker");
    await expect(picker).toBeVisible();

    // Simulate continuous picker input events (dragging in the native
    // color picker): previews only, no revision advance.
    for (const value of ["#ff0000", "#00ff00", "#0000ff"]) {
      await picker.evaluate((el, v) => {
        const input = el as HTMLInputElement;
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
        setter?.call(input, v);
        input.dispatchEvent(new Event("input", { bubbles: true }));
      }, value);
    }
    expect(await getRevisionNumber(page)).toBe(revisionAfterDraw);

    // Picker close fires `change` once: exactly one commit.
    await picker.evaluate((el) => {
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await expect.poll(() => getRevisionNumber(page)).toBe(revisionAfterDraw + 1);
    expect(await countCanvasColorPixels(page, [0, 0, 255])).toBeGreaterThan(0);

    // One undo returns to the pre-picker fill (single logical edit).
    await page.keyboard.press("Control+z");
    await expect.poll(() => countCanvasColorPixels(page, [0, 0, 255])).toBe(0);
  });
});
