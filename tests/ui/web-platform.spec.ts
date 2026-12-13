import * as fs from "node:fs";

import { drawRectangle, expect, getLayerOrder, test } from "./fixtures";

// Phase 3W experimental web support: browser import/export through the
// shared Rust archive implementation, download saves, and OPFS/IDB
// autosave restore. All persistence here is EXPLICITLY experimental —
// downloads remain the durable save in the browser.
//
// M02.9 P2 note: Chromium now takes the File System Access path when
// available (covered by browser-filesystem.spec.ts). These legacy-path
// tests explicitly remove the FSAccess APIs to exercise the input-file
// import and Download Copy fallback.
async function disableFsAccess(page: import("@playwright/test").Page) {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w.showSaveFilePicker = undefined;
    w.showOpenFilePicker = undefined;
  });
  await page.reload();
}

test.describe("experimental web platform", () => {
  test("imports a .vekta file through the browser file picker", async ({ editorPage: page }) => {
    await disableFsAccess(page);
    await page.getByText("File", { exact: true }).click();
    const [chooser] = await Promise.all([
      page.waitForEvent("filechooser"),
      page.getByRole("menuitem", { name: /Open/ }).click(),
    ]);
    await chooser.setFiles("samples/getting-started.vekta");
    await expect.poll(() => getLayerOrder(page)).not.toHaveLength(0);
    expect((await getLayerOrder(page)).length).toBeGreaterThan(3);
  });

  test("Ctrl+S downloads a labeled copy in the Download Copy fallback", async ({
    editorPage: page,
  }) => {
    await disableFsAccess(page);
    await drawRectangle(page, {
      xFrac: 0.3,
      yFrac: 0.3,
      wFrac: 0.2,
      hFrac: 0.18,
    });
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      page.keyboard.press("Control+s"),
    ]);
    expect(download.suggestedFilename()).toMatch(/\.vekta$/);
    const path = await download.path();
    expect(path).toBeTruthy();
    expect(fs.statSync(path as string).size).toBeGreaterThan(0);
    await expect(page.getByText(/Downloaded copy/)).toBeVisible();
  });

  test("OPFS autosave restores the document after reload (experimental)", async ({
    editorPage: page,
  }) => {
    const hasOpfs = await page.evaluate(async () => {
      try {
        return Boolean(navigator.storage && typeof navigator.storage.getDirectory === "function");
      } catch {
        return false;
      }
    });
    test.skip(!hasOpfs, "OPFS unavailable in this browser context");

    await page.getByRole("button", { name: /Autosave Off/ }).click();
    await drawRectangle(page, {
      xFrac: 0.35,
      yFrac: 0.35,
      wFrac: 0.2,
      hFrac: 0.18,
    });
    // Debounced (1.5s) OPFS write lands the autosave archive.
    await expect
      .poll(
        () =>
          page.evaluate(async () => {
            try {
              const root = await navigator.storage.getDirectory();
              await root.getFileHandle("vekta-autosave.vekta");
              return true;
            } catch {
              return false;
            }
          }),
        { timeout: 15_000 },
      )
      .toBe(true);

    await page.reload();
    await expect.poll(() => getLayerOrder(page)).toContain("Rectangle 1");
    await expect(page.getByText(/Recovered browser autosave/)).toBeVisible();
  });
});
