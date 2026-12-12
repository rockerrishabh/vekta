import { drawRectangle, expect, getLayerOrder, test } from "./fixtures";

// Phase 3 frame presets: the Frame-tool inspector shows the versioned
// catalog; one click creates a sized frame (selected, labeled on the
// canvas); applying another preset resizes it in place with child
// local poses preserved, as one undoable transaction.
test.describe("frame presets", () => {
  test("preset creation, label, identity-preserving resize and undo", async ({
    editorPage: page,
  }) => {
    await page.getByRole("button", { name: "Frame Tool" }).click();
    await expect(page.getByText("Frame presets")).toBeVisible();
    await expect(page.getByText("Phone", { exact: true })).toBeVisible();

    await page.getByRole("button", { name: /Laptop 14 inch/ }).click();
    await expect.poll(() => getLayerOrder(page)).toContain("Laptop 14 inch");
    await expect(page.getByLabel("W", { exact: true })).toHaveValue("1440");
    await expect(page.getByLabel("H", { exact: true })).toHaveValue("900");
    await expect(page.locator('[data-frame-label="Laptop 14 inch"]')).toBeVisible();

    // Draw a child rectangle inside the frame and record its local pose.
    await drawRectangle(page, {
      xFrac: 0.45,
      yFrac: 0.45,
      wFrac: 0.1,
      hFrac: 0.1,
    });
    const childX = await page.getByLabel("X", { exact: true }).inputValue();
    const childY = await page.getByLabel("Y", { exact: true }).inputValue();

    // Select the frame again and apply a phone preset: same identity,
    // new size, child local pose unchanged.
    await page.getByRole("button", { name: "Laptop 14 inch", exact: true }).click();
    await page.getByLabel("Frame preset").selectOption("phone-standard");
    await expect(page.getByLabel("W", { exact: true })).toHaveValue("390");
    await expect(page.getByLabel("H", { exact: true })).toHaveValue("844");

    await page.getByRole("button", { name: "Rectangle 1", exact: true }).click();
    await expect(page.getByLabel("X", { exact: true })).toHaveValue(childX);
    await expect(page.getByLabel("Y", { exact: true })).toHaveValue(childY);

    // One undo restores the preset size on the same frame.
    await page.keyboard.press("Control+z");
    await page.getByRole("button", { name: "Laptop 14 inch", exact: true }).click();
    await expect(page.getByLabel("W", { exact: true })).toHaveValue("1440");
    await expect(page.getByLabel("H", { exact: true })).toHaveValue("900");
  });

  test("custom size creation with swapped dimensions", async ({ editorPage: page }) => {
    await page.getByRole("button", { name: "Frame Tool" }).click();
    await page.getByLabel("Custom frame width").fill("500");
    await page.getByLabel("Custom frame height").fill("700");
    await page.getByRole("button", { name: "Create custom frame" }).click();
    await expect(page.getByLabel("W", { exact: true })).toHaveValue("500");
    await expect(page.getByLabel("H", { exact: true })).toHaveValue("700");
  });
});
