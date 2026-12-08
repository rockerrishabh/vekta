import { test as base, expect, type Page } from "@playwright/test";

export const test = base.extend<{ editorPage: Page }>({
  editorPage: async ({ page }, use) => {
    const pageErrors: string[] = [];
    page.on("pageerror", (err) => {
      pageErrors.push(err.message);
    });

    await page.goto("/?renderer=cpu");
    await expect(page.getByRole("button", { name: /vello_cpu/ })).toBeVisible({
      timeout: 20_000,
    });

    const canvas = page.getByLabel("Editor canvas");
    await expect(canvas).toBeVisible();
    await page.waitForFunction(() => {
      const el = document.querySelector('canvas[aria-label="Editor canvas"]');
      return el instanceof HTMLCanvasElement && el.width > 0 && el.height > 0;
    });

    await use(page);
    expect(pageErrors).toEqual([]);
  },
});

export { expect };

export interface CanvasRegion {
  xFrac: number;
  yFrac: number;
  wFrac: number;
  hFrac: number;
}

export async function getCanvasBox(page: Page) {
  const box = await page.getByLabel("Editor canvas").boundingBox();
  if (!box) {
    throw new Error("Editor canvas bounding box unavailable");
  }
  return box;
}

export async function drawRectangle(page: Page, region: CanvasRegion) {
  const box = await getCanvasBox(page);
  const startX = box.x + box.width * region.xFrac;
  const startY = box.y + box.height * region.yFrac;
  const endX = startX + box.width * region.wFrac;
  const endY = startY + box.height * region.hFrac;

  await page.getByRole("button", { name: "Rectangle Tool" }).click();
  await page.mouse.move(startX, startY);
  await page.mouse.down();
  await page.mouse.move(endX, endY, { steps: 6 });
  await page.mouse.up();

  return {
    centerX: (startX + endX) * 0.5,
    centerY: (startY + endY) * 0.5,
  };
}

export async function drawFrame(page: Page, region: CanvasRegion) {
  const box = await getCanvasBox(page);
  const startX = box.x + box.width * region.xFrac;
  const startY = box.y + box.height * region.yFrac;
  const endX = startX + box.width * region.wFrac;
  const endY = startY + box.height * region.hFrac;

  await page.getByRole("button", { name: "Frame Tool" }).click();
  await page.mouse.move(startX, startY);
  await page.mouse.down();
  await page.mouse.move(endX, endY, { steps: 6 });
  await page.mouse.up();

  return {
    centerX: (startX + endX) * 0.5,
    centerY: (startY + endY) * 0.5,
  };
}

export async function getLayerOrder(page: Page): Promise<string[]> {
  return page
    .locator("[data-layer-name]")
    .evaluateAll((els) => els.map((el) => el.getAttribute("data-layer-name") ?? ""));
}

export async function getRevisionNumber(page: Page): Promise<number> {
  const text = await page
    .locator("header")
    .getByText(/^r\d+$/)
    .innerText();
  return Number.parseInt(text.slice(1), 10);
}

export async function sampleCanvasPixelAtClient(
  page: Page,
  clientX: number,
  clientY: number,
): Promise<[number, number, number, number]> {
  return page.evaluate(
    ({ cx, cy }) => {
      const canvas = document.querySelector('canvas[aria-label="Editor canvas"]');
      if (!(canvas instanceof HTMLCanvasElement)) {
        throw new Error("Editor canvas missing");
      }
      const rect = canvas.getBoundingClientRect();
      const px = Math.max(
        0,
        Math.min(canvas.width - 1, Math.round(((cx - rect.left) / rect.width) * canvas.width)),
      );
      const py = Math.max(
        0,
        Math.min(canvas.height - 1, Math.round(((cy - rect.top) / rect.height) * canvas.height)),
      );
      const ctx = canvas.getContext("2d");
      if (!ctx) {
        throw new Error("Canvas 2D context missing");
      }
      const data = ctx.getImageData(px, py, 1, 1).data;
      return [data[0], data[1], data[2], data[3]] as [number, number, number, number];
    },
    { cx: clientX, cy: clientY },
  );
}

export async function countCanvasColorPixels(
  page: Page,
  targetRgb: [number, number, number],
  tolerance = 10,
): Promise<number> {
  return page.evaluate(
    ({ rgb, tol }) => {
      const canvas = document.querySelector('canvas[aria-label="Editor canvas"]');
      if (!(canvas instanceof HTMLCanvasElement)) {
        throw new Error("Editor canvas missing");
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) {
        throw new Error("Canvas 2D context missing");
      }
      const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
      let count = 0;
      for (let i = 0; i < data.length; i += 4) {
        if (
          Math.abs(data[i] - rgb[0]) <= tol &&
          Math.abs(data[i + 1] - rgb[1]) <= tol &&
          Math.abs(data[i + 2] - rgb[2]) <= tol
        ) {
          count += 1;
        }
      }
      return count;
    },
    { rgb: targetRgb, tol: tolerance },
  );
}

export async function getCanvasDataUrl(page: Page): Promise<string> {
  return page.evaluate(() => {
    const canvas = document.querySelector('canvas[aria-label="Editor canvas"]');
    if (!(canvas instanceof HTMLCanvasElement)) {
      throw new Error("Editor canvas missing");
    }
    return canvas.toDataURL();
  });
}

export async function getCanvasCursorStyle(page: Page): Promise<string> {
  return page.evaluate(() => {
    const canvas = document.querySelector('canvas[aria-label="Editor canvas"]');
    if (!(canvas instanceof HTMLCanvasElement)) {
      throw new Error("Editor canvas missing");
    }
    return canvas.style.cursor;
  });
}
