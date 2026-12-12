import { drawRectangle, expect, getLayerOrder, getRevisionNumber, test } from "./fixtures";

test.describe("phase 1B workspace completion", () => {
  test("duplicate page clones content with fresh identity and undoes atomically", async ({
    editorPage: page,
  }) => {
    await drawRectangle(page, {
      xFrac: 0.3,
      yFrac: 0.3,
      wFrac: 0.2,
      hFrac: 0.18,
    });
    const pageRows = page.locator("[data-page-id]");
    await expect(pageRows).toHaveCount(1);
    const revisionBefore = await getRevisionNumber(page);

    await page.getByRole("button", { name: "Duplicate Page 1" }).click();

    await expect(pageRows).toHaveCount(2);
    await expect.poll(() => getRevisionNumber(page)).toBe(revisionBefore + 1);
    // Duplicate is active and carries the cloned rectangle.
    expect(await getLayerOrder(page)).toContain("Rectangle 1");
    const ids = await page.evaluate(() =>
      [...document.querySelectorAll("[data-page-id]")].map((el) => el.getAttribute("data-page-id")),
    );
    expect(new Set(ids).size).toBe(2);

    // One undo removes exactly the duplicated page.
    await page.keyboard.press("Control+z");
    await expect(pageRows).toHaveCount(1);

    // Redo restores it with the same identity.
    await page.keyboard.press("Control+y");
    await expect(pageRows).toHaveCount(2);
    const idsAfterRedo = await page.evaluate(() =>
      [...document.querySelectorAll("[data-page-id]")].map((el) => el.getAttribute("data-page-id")),
    );
    expect(idsAfterRedo).toEqual(ids);
  });

  test("header title editing commits once and undoes", async ({ editorPage: page }) => {
    const title = page.locator("header").getByText("Untitled", { exact: true });
    await title.dblclick();
    const input = page.getByLabel("Document title");
    await expect(input).toBeVisible();
    await input.fill("My Renamed Doc");
    await input.press("Enter");

    await expect(page.locator("header").getByText("My Renamed Doc", { exact: true })).toBeVisible();

    await page.keyboard.press("Control+z");
    await expect(page.locator("header").getByText("Untitled", { exact: true })).toBeVisible();
  });

  test("zoom menu reports percentage and applies zoom actions", async ({ editorPage: page }) => {
    const zoomButton = page.getByRole("button", {
      name: /Zoom \d+ percent\. Open zoom menu\./,
    });
    await expect(zoomButton).toBeVisible();
    const initialLabel = await zoomButton.getAttribute("aria-label");

    await zoomButton.click();
    const menu = page.getByRole("menu", { name: "Zoom" });
    await expect(menu).toBeVisible();
    await menu.getByRole("menuitem", { name: /Zoom In/ }).click();
    await expect(menu).toBeHidden();
    await expect.poll(() => zoomButton.getAttribute("aria-label")).not.toBe(initialLabel);
  });

  test("diagnostics popover shows revision and renderer, toggles closed", async ({
    editorPage: page,
  }) => {
    await page.getByRole("button", { name: "Diagnostics" }).click();
    const panel = page.getByLabel("Diagnostics details", { exact: true });
    await expect(panel).toBeVisible();
    await expect(panel.getByText("Revision")).toBeVisible();
    await expect(panel.getByText("Renderer")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
  });

  test("Ctrl+\\ hides and restores editor UI", async ({ editorPage: page }) => {
    const layers = page.locator('[data-panel="layers"]');
    await expect(layers).toBeVisible();
    await page.keyboard.press("Control+\\");
    await expect(layers).toBeHidden();
    await page.keyboard.press("Control+\\");
    await expect(layers).toBeVisible();
  });
});
