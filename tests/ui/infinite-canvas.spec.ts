import {
  countCanvasColorPixels,
  drawFrame,
  drawRectangle,
  expect,
  getCanvasBox,
  getLayerOrder,
  test,
} from "./fixtures";

const DEFAULT_BLUE: [number, number, number] = [59, 130, 246];

// Phase 2 continuous canvas: new documents/pages are infinite
// surfaces (no fixed board), frames are bounded surfaces inside
// them, and free-floating objects live on the page itself —
// including at negative coordinates reached by panning.
test.describe("infinite canvas", () => {
  test("new document is an infinite page with free-floating objects", async ({
    editorPage: page,
  }) => {
    // Page inspector reports the infinite surface and disables dims.
    await expect(page.getByText("Infinite canvas — no fixed page size.")).toBeVisible();
    await expect(page.getByLabel("Page width")).toBeDisabled();
    await expect(page.getByLabel("Page height")).toBeDisabled();

    // A bounded frame plus a free-floating rectangle outside it.
    await drawFrame(page, { xFrac: 0.15, yFrac: 0.15, wFrac: 0.3, hFrac: 0.3 });
    await drawRectangle(page, {
      xFrac: 0.6,
      yFrac: 0.55,
      wFrac: 0.18,
      hFrac: 0.16,
    });
    const layers = await getLayerOrder(page);
    expect(layers.some((n) => n.startsWith("Frame"))).toBe(true);
    expect(layers).toContain("Rectangle 1");
    expect(await countCanvasColorPixels(page, DEFAULT_BLUE)).toBeGreaterThan(0);

    // Pan with the Hand tool so negative coordinates are on screen,
    // then draw another rectangle there.
    const box = await getCanvasBox(page);
    await page.getByRole("button", { name: "Hand Tool" }).click();
    await page.mouse.move(box.x + box.width * 0.4, box.y + box.height * 0.4);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.75, box.y + box.height * 0.7, {
      steps: 8,
    });
    await page.mouse.up();
    await drawRectangle(page, {
      xFrac: 0.08,
      yFrac: 0.08,
      wFrac: 0.12,
      hFrac: 0.1,
    });
    expect(await getLayerOrder(page)).toContain("Rectangle 2");

    // Fit Content (View menu) brings everything back into view.
    await page.getByText("View", { exact: true }).click();
    await page.getByRole("menuitem", { name: /Fit Content/ }).click();
    await expect.poll(() => countCanvasColorPixels(page, DEFAULT_BLUE)).toBeGreaterThan(0);
  });

  test("added pages are infinite", async ({
    editorPage: page,
  }) => {
    await page.getByRole("button", { name: "Add Page" }).click();
    await expect(page.getByLabel("Page width")).toBeDisabled();
    await expect(page.getByText("Infinite canvas — no fixed page size.")).toBeVisible();
  });
});
