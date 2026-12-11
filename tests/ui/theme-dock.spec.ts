import {
  countCanvasColorPixels,
  drawRectangle,
  expect,
  getCanvasBox,
  sampleCanvasPixelAtClient,
  test,
} from "./fixtures";

const DEFAULT_BLUE: [number, number, number] = [59, 130, 246];

test.describe("theme system and floating tool dock", () => {
  test("theme toggle cycles system/light/dark and persists", async ({ editorPage: page }) => {
    const isDark = () => page.evaluate(() => document.documentElement.classList.contains("dark"));
    const toggle = page.getByRole("button", { name: /Theme:/ });
    await expect(toggle).toBeVisible();

    // Initial preference is system (fresh browser context).
    await expect(toggle).toHaveAttribute("aria-label", /Theme: system/);

    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-label", /Theme: light/);
    await expect.poll(isDark).toBe(false);

    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-label", /Theme: dark/);
    await expect.poll(isDark).toBe(true);

    // Persisted across reload.
    await page.reload();
    await expect(page.getByRole("button", { name: /Theme: dark/ })).toBeVisible();
    await expect.poll(isDark).toBe(true);
  });

  test("dock shows implemented tools with pressed state; H/V shortcuts switch", async ({
    editorPage: page,
  }) => {
    await expect(page.getByRole("button", { name: "Select Tool" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.getByRole("button", { name: "Hand Tool" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Frame Tool" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Rectangle Tool" })).toBeVisible();

    await page.keyboard.press("h");
    await expect(page.getByRole("button", { name: "Hand Tool" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    await page.keyboard.press("v");
    await expect(page.getByRole("button", { name: "Select Tool" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  test("Hand tool drag pans the canvas (content moves on screen)", async ({ editorPage: page }) => {
    const drawn = await drawRectangle(page, {
      xFrac: 0.35,
      yFrac: 0.35,
      wFrac: 0.2,
      hFrac: 0.18,
    });
    const before = await sampleCanvasPixelAtClient(page, drawn.centerX, drawn.centerY);
    expect(Math.abs(before[2] - DEFAULT_BLUE[2])).toBeLessThanOrEqual(8);
    const blueBefore = await countCanvasColorPixels(page, DEFAULT_BLUE);

    await page.getByRole("button", { name: "Hand Tool" }).click();
    await page.mouse.move(drawn.centerX, drawn.centerY);
    await page.mouse.down();
    await page.mouse.move(drawn.centerX + 140, drawn.centerY + 30, {
      steps: 6,
    });
    await page.mouse.up();

    // The rectangle moved with the pan: its original center is no
    // longer blue, and total blue coverage is preserved (moved, not lost).
    const after = await sampleCanvasPixelAtClient(page, drawn.centerX, drawn.centerY);
    // Red channel distinguishes the blue rect (59) from the white page
    // background (255); the blue channel alone cannot (246 vs 255).
    expect(Math.abs(after[0] - DEFAULT_BLUE[0])).toBeGreaterThan(40);
    expect(await countCanvasColorPixels(page, DEFAULT_BLUE)).toBeGreaterThan(
      Math.floor(blueBefore * 0.8),
    );
  });

  test("Pages list supports arrow-key focus navigation", async ({ editorPage: page }) => {
    await page.getByRole("button", { name: "Add Page" }).click();
    await page.waitForTimeout(300);
    const ids = await page.evaluate(() =>
      [...document.querySelectorAll("[data-page-id]")].map((el) => el.getAttribute("data-page-id")),
    );
    expect(ids.length).toBe(2);

    await page.evaluate(() => {
      document.querySelector<HTMLButtonElement>("[data-page-id] button")?.focus();
    });
    const focusedRowId = () =>
      page.evaluate(() =>
        document.activeElement?.closest("[data-page-id]")?.getAttribute("data-page-id"),
      );
    expect(await focusedRowId()).toBe(ids[0]);

    await page.keyboard.press("ArrowDown");
    await expect.poll(focusedRowId).toBe(ids[1]);

    await page.keyboard.press("ArrowUp");
    await expect.poll(focusedRowId).toBe(ids[0]);
    await getCanvasBox(page);
  });
});
