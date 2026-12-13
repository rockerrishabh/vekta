import { drawRectangle, expect, getLayerOrder, test } from "./fixtures";

interface FakeFsState {
  files: Map<string, { bytes: Uint8Array; lastModified: number; version: number }>;
  saveCalls: number;
  openCalls: number;
  denyPermission: boolean;
  cancelNextSave: boolean;
  slowClose: boolean;
  arrayBufferCalled?: boolean;
  _closeGate: Promise<void>;
  _releaseClose: () => void;
  _version: number;
}

declare global {
  interface Window {
    __fakeFs: FakeFsState;
    showSaveFilePicker: unknown;
    showOpenFilePicker: unknown;
  }
}

// M02.9 P2: browser File System Access save semantics. The fake
// FileSystemAccess implementation below is an in-memory store with
// real handle/write/close semantics; Chromium capability presence is
// asserted separately against the real API surface. OPFS autosave
// remains independent (covered by web-platform.spec.ts).

const FAKE_FS_INIT = `
window.__fakeFs = {
  files: new Map(),
  saveCalls: 0,
  openCalls: 0,
  denyPermission: false,
  cancelNextSave: false,
  slowClose: false,
  _closeGate: null,
  _releaseClose: null,
  _version: 0,
};
window.__fakeFs._closeGate = new Promise((res) => { window.__fakeFs._releaseClose = res; });
function __fakeHandle(name) {
  return {
    kind: "file",
    name,
    async getFile() {
      const e = window.__fakeFs.files.get(name);
      const bytes = e ? e.bytes : [];
      const lm = e ? e.lastModified : Date.now();
      const f = new File([bytes], name, { lastModified: lm });
      return f;
    },
    async createWritable() {
      const chunks = [];
      return {
        async write(d) { chunks.push(new Uint8Array(d)); },
        async close() {
          if (window.__fakeFs.slowClose) await window.__fakeFs._closeGate;
          let total = 0;
          for (const c of chunks) total += c.length;
          const all = new Uint8Array(total);
          let off = 0;
          for (const c of chunks) { all.set(c, off); off += c.length; }
          window.__fakeFs._version += 1;
          window.__fakeFs.files.set(name, { bytes: all, lastModified: Date.now() + window.__fakeFs._version, version: window.__fakeFs._version });
        },
      };
    },
    async queryPermission() { return window.__fakeFs.denyPermission ? "denied" : "granted"; },
    async requestPermission() { return window.__fakeFs.denyPermission ? "denied" : "granted"; },
  };
}
window.showSaveFilePicker = async (opts) => {
  window.__fakeFs.saveCalls += 1;
  if (window.__fakeFs.cancelNextSave) {
    window.__fakeFs.cancelNextSave = false;
    throw new DOMException("The user aborted a request.", "AbortError");
  }
  const base = (opts && opts.suggestedName) || "picked.vekta";
  const name = window.__fakeFs.saveCalls > 1 && !window.__fakeFs.files.has(base)
    ? base
    : window.__fakeFs.saveCalls > 1
      ? base.replace(/\\.vekta$/, "-copy.vekta")
      : base;
  return __fakeHandle(name);
};
window.showOpenFilePicker = async () => {
  window.__fakeFs.openCalls += 1;
  const first = window.__fakeFs.files.keys().next().value || "opened.vekta";
  return [__fakeHandle(first)];
};
`;

async function dirtyDot(page: import("@playwright/test").Page) {
  return page.locator('span[title="Unsaved changes"]').count();
}

test.describe("browser filesystem access saving", () => {
  test("Chromium exposes the real File System Access APIs", async ({ editorPage: page }) => {
    const caps = await page.evaluate(() => ({
      save: typeof window.showSaveFilePicker,
      open: typeof window.showOpenFilePicker,
    }));
    expect(caps.save).toBe("function");
    expect(caps.open).toBe("function");
  });

  test("first Save prompts and persists; repeated Save reuses the handle; Save As rebinds after close", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });

    await page.keyboard.press("Control+s");
    await expect.poll(() => page.evaluate(() => window.__fakeFs.saveCalls)).toBe(1);
    await expect.poll(() => page.evaluate(() => window.__fakeFs.files.size)).toBe(1);
    await expect.poll(() => dirtyDot(page)).toBe(0);

    // Repeated Save: same handle, no new prompt.
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    await page.keyboard.press("Control+s");
    await expect.poll(() => page.evaluate(() => window.__fakeFs.saveCalls)).toBe(1);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const e = [...window.__fakeFs.files.values()][0];
          return e ? e.version : 0;
        }),
      )
      .toBe(2);
    await expect.poll(() => dirtyDot(page)).toBe(0);

    // Save As prompts and rebinds (stub picks a -copy name).
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.6, wFrac: 0.15, hFrac: 0.15 });
    await page.keyboard.press("Control+Shift+s");
    await expect.poll(() => page.evaluate(() => window.__fakeFs.saveCalls)).toBe(2);
    await expect.poll(() => page.evaluate(() => window.__fakeFs.files.size)).toBe(2);
    await expect.poll(() => dirtyDot(page)).toBe(0);

    // Next Save writes the NEW binding without prompting.
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.6, wFrac: 0.15, hFrac: 0.15 });
    await page.keyboard.press("Control+s");
    await expect.poll(() => page.evaluate(() => window.__fakeFs.saveCalls)).toBe(2);
    await expect.poll(() => dirtyDot(page)).toBe(0);
  });

  test("cancelling Save As preserves the original handle and dirty state", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    await page.keyboard.press("Control+s");
    await expect.poll(() => dirtyDot(page)).toBe(0);

    await page.evaluate(() => {
      window.__fakeFs.cancelNextSave = true;
    });
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    await page.keyboard.press("Control+Shift+s");
    // Picker aborted: still dirty, original binding intact.
    await expect.poll(() => dirtyDot(page)).toBe(1);

    await page.keyboard.press("Control+s");
    await expect.poll(() => dirtyDot(page)).toBe(0);
    await expect.poll(() => page.evaluate(() => window.__fakeFs.files.size)).toBe(1);
  });

  test("concurrent edit during write remains dirty beyond the captured revision", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    await page.evaluate(() => {
      window.__fakeFs.slowClose = true;
    });
    await page.keyboard.press("Control+s");
    // Wait until the write is in-flight (close gated), then edit more.
    await expect.poll(() => page.evaluate(() => window.__fakeFs.saveCalls)).toBe(1);
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    await page.evaluate(() => {
      window.__fakeFs._releaseClose();
    });
    // Captured revision saved; the concurrent edit must remain dirty.
    await expect.poll(() => page.evaluate(() => window.__fakeFs.files.size)).toBe(1);
    await expect.poll(() => dirtyDot(page)).toBe(1);
  });

  test("permission denial and external modification refuse the write and preserve dirty", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    await page.keyboard.press("Control+s");
    await expect.poll(() => dirtyDot(page)).toBe(0);

    // Denied permission on next save.
    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    await page.evaluate(() => {
      window.__fakeFs.denyPermission = true;
    });
    await page.keyboard.press("Control+s");
    await expect(page.getByText(/Permission denied/)).toBeVisible();
    await expect.poll(() => dirtyDot(page)).toBe(1);

    // Permission restored; external modification meanwhile.
    await page.evaluate(() => {
      window.__fakeFs.denyPermission = false;
      const key = window.__fakeFs.files.keys().next().value;
      if (!key) return;
      const e = window.__fakeFs.files.get(key);
      if (!e) return;
      window.__fakeFs.files.set(key, {
        bytes: new Uint8Array([1, 2, 3]),
        lastModified: e.lastModified + 60000,
        version: e.version,
      });
    });
    await page.keyboard.press("Control+s");
    await expect(page.getByText(/changed outside Vekta/)).toBeVisible();
    await expect.poll(() => dirtyDot(page)).toBe(1);
    const version = await page.evaluate(() => {
      const e = [...window.__fakeFs.files.values()][0];
      return e ? e.version : -1;
    });
    expect(version).toBe(1);
  });

  test("unsupported browser falls back to an explicitly labeled Download Copy that never marks saved", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(() => {
      window.showSaveFilePicker = undefined;
      window.showOpenFilePicker = undefined;
    });
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    await page.getByText("File", { exact: true }).click();
    await expect(page.getByRole("menuitem", { name: /Download Copy/ }).first()).toBeVisible();
    await page.keyboard.press("Escape");

    const [download] = await Promise.all([
      page.waitForEvent("download"),
      page.keyboard.press("Control+s"),
    ]);
    expect(download.suggestedFilename()).toMatch(/\.vekta$/);
    await expect(page.getByText(/Downloaded copy/)).toBeVisible();
    // Download Copy is not a save: dirty state preserved.
    await expect.poll(() => dirtyDot(page)).toBe(1);
  });

  test("Open via File System Access reimports the stored file", async ({ editorPage: page }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    await page.keyboard.press("Control+s");
    await expect.poll(() => dirtyDot(page)).toBe(0);
    const before = await getLayerOrder(page);

    await drawRectangle(page, { xFrac: 0.55, yFrac: 0.3, wFrac: 0.15, hFrac: 0.15 });
    expect(await getLayerOrder(page)).not.toEqual(before);

    await page.getByText("File", { exact: true }).click();
    await page.getByRole("menuitem", { name: /Open/ }).click();
    // Dirty document: the guard intercepts first; Discard resumes the
    // open intent, which then reaches the FSAccess picker.
    await page.getByRole("button", { name: "Discard", exact: true }).click();
    await expect.poll(() => page.evaluate(() => window.__fakeFs.openCalls)).toBe(1);
    await expect.poll(() => getLayerOrder(page)).toEqual(before);
  });

  // M02.9 P5: ingress bound enforced from metadata BEFORE arrayBuffer().
  test("oversized archive is rejected before reading, document preserved", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await page.evaluate(() => {
      window.__fakeFs.arrayBufferCalled = false;
      window.showOpenFilePicker = async () => [
        {
          kind: "file",
          name: "huge.vekta",
          getFile: async () =>
            ({
              size: 512 * 1024 * 1024 + 1,
              name: "huge.vekta",
              arrayBuffer: async () => {
                window.__fakeFs.arrayBufferCalled = true;
                return new ArrayBuffer(0);
              },
            }) as unknown as File,
          createWritable: async () => {
            throw new Error("not writable");
          },
          queryPermission: async () => "granted",
          requestPermission: async () => "granted",
        },
      ];
    });
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    const before = await getLayerOrder(page);
    await page.getByText("File", { exact: true }).click();
    await page.getByRole("menuitem", { name: /Open/ }).click();
    await page.getByRole("button", { name: "Discard", exact: true }).click();
    await expect(page.getByText(/Archive is too large/)).toBeVisible();
    expect(await page.evaluate(() => window.__fakeFs.arrayBufferCalled)).toBe(false);
    expect(await getLayerOrder(page)).toEqual(before);
  });

  test("boundary-sized archive passes ingress and fails at parse, document preserved", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(FAKE_FS_INIT);
    await page.reload();
    await page.evaluate(() => {
      window.__fakeFs.arrayBufferCalled = false;
      window.showOpenFilePicker = async () => [
        {
          kind: "file",
          name: "boundary.vekta",
          getFile: async () =>
            ({
              size: 512 * 1024 * 1024,
              name: "boundary.vekta",
              arrayBuffer: async () => {
                window.__fakeFs.arrayBufferCalled = true;
                return new Uint8Array([1, 2, 3, 4]).buffer;
              },
            }) as unknown as File,
          createWritable: async () => {
            throw new Error("not writable");
          },
          queryPermission: async () => "granted",
          requestPermission: async () => "granted",
        },
      ];
    });
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    const before = await getLayerOrder(page);
    await page.getByText("File", { exact: true }).click();
    await page.getByRole("menuitem", { name: /Open/ }).click();
    await page.getByRole("button", { name: "Discard", exact: true }).click();
    await expect.poll(() => page.evaluate(() => window.__fakeFs.arrayBufferCalled)).toBe(true);
    await expect.poll(() => getLayerOrder(page)).toEqual(before);
  });

  test("malformed archive via legacy input preserves the active document", async ({
    editorPage: page,
  }) => {
    await page.addInitScript(() => {
      const w = window as unknown as Record<string, unknown>;
      w.showSaveFilePicker = undefined;
      w.showOpenFilePicker = undefined;
    });
    await page.reload();
    await drawRectangle(page, { xFrac: 0.3, yFrac: 0.3, wFrac: 0.2, hFrac: 0.18 });
    const before = await getLayerOrder(page);
    await page.getByText("File", { exact: true }).click();
    await page.getByRole("menuitem", { name: /Open/ }).click();
    // Dirty document: discard through the guard to resume the intent.
    const chooserPromise = page.waitForEvent("filechooser");
    await page.getByRole("button", { name: "Discard", exact: true }).click();
    const chooser = await chooserPromise;
    await chooser.setFiles({
      name: "bad.vekta",
      mimeType: "application/octet-stream",
      buffer: Buffer.from("this is not a zip archive"),
    });
    await expect.poll(() => getLayerOrder(page)).toEqual(before);
  });
});
