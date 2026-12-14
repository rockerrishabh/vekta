/**
 * Browser user-visible file saving via the File System Access API
 * (M02.9 P2), independent from OPFS/IndexedDB autosave (browserStorage).
 *
 * Semantics:
 * - Save writes the retained authorized handle in place; Save As
 *   prompts for a new destination and rebinds ONLY after the writable
 *   stream closes successfully.
 * - Handles are stored per document ID in IndexedDB so repeated saves
 *   (and sessions) reuse the same authorization without prompting.
 * - External modification is detected by size+lastModified fingerprint
 *   before writing; mismatch refuses the overwrite (dirty preserved).
 * - Unsupported browsers use the explicitly labeled Download Copy
 *   fallback in EditorShell and never reach this module.
 */

/**
 * Compressed archive ingress limit for browser loading paths
 * (M02.9 P5). Aligned with the core decompression cap
 * (MAX_TOTAL_ARCHIVE_BYTES = 512 MiB in vekta-core): anything larger
 * compressed cannot pass core validation anyway, and materializing it
 * in the tab (JS bytes + Rust copy) risks OOM. Checked BEFORE
 * `file.arrayBuffer()` on every browser ingress path (FSAccess
 * picker, legacy input, OPFS restore) so oversized files are rejected
 * from metadata alone, without replacing the active document.
 */
export const MAX_BROWSER_ARCHIVE_BYTES = 512 * 1024 * 1024;

export function archiveTooLargeMessage(size: number): string {
  return `Archive is too large (${size} bytes; limit ${MAX_BROWSER_ARCHIVE_BYTES} bytes). The document was not opened.`;
}

export interface FsWritable {
  write(data: BufferSource): Promise<void>;
  close(): Promise<void>;
}

export interface FsHandleLike {
  kind: string;
  name: string;
  getFile(): Promise<File>;
  createWritable(): Promise<FsWritable>;
  queryPermission(descriptor?: { mode?: string }): Promise<PermissionState>;
  requestPermission(descriptor?: { mode?: string }): Promise<PermissionState>;
}

export interface FileFingerprint {
  size: number;
  lastModified: number;
}

export interface StoredFileBinding extends FileFingerprint {
  handle: FsHandleLike;
}

type ShowSavePicker = (options?: unknown) => Promise<FsHandleLike>;
type ShowOpenPicker = (options?: unknown) => Promise<FsHandleLike[]>;

function savePicker(): ShowSavePicker | null {
  if (typeof window === "undefined") return null;
  const w = window as unknown as { showSaveFilePicker?: ShowSavePicker };
  return typeof w.showSaveFilePicker === "function" ? w.showSaveFilePicker : null;
}

function openPicker(): ShowOpenPicker | null {
  if (typeof window === "undefined") return null;
  const w = window as unknown as { showOpenFilePicker?: ShowOpenPicker };
  return typeof w.showOpenFilePicker === "function" ? w.showOpenFilePicker : null;
}

/**
 * Download-Copy fallback transport (unsupported browsers): triggers a
 * browser download of the given bytes. This never establishes saved
 * state — callers must not mark saved or ack as persisted for it.
 */
export function downloadBytesCopy(bytes: Uint8Array, suggestedName: string): void {
  const blob = new Blob([bytes as unknown as BlobPart], {
    type: "application/octet-stream",
  });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = suggestedName;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function supportsFileSystemAccess(): boolean {
  return savePicker() !== null && openPicker() !== null;
}

function isAbortError(err: unknown): boolean {
  return err instanceof DOMException && err.name === "AbortError";
}

/** user gesture required; returns null on cancel, throws on real errors */
export async function pickSaveHandle(suggestedName: string): Promise<FsHandleLike | null> {
  const pick = savePicker();
  if (!pick) throw new Error("File System Access is not supported in this browser");
  try {
    return await pick({
      suggestedName,
      types: [
        {
          description: "Vekta Document",
          accept: { "application/octet-stream": [".vekta"] },
        },
      ],
    });
  } catch (err) {
    if (isAbortError(err)) return null;
    throw err;
  }
}

/** returns null on cancel, throws on real errors */
export async function pickOpenHandle(): Promise<FsHandleLike | null> {
  const pick = openPicker();
  if (!pick) throw new Error("File System Access is not supported in this browser");
  try {
    const handles = await pick({
      types: [
        {
          description: "Vekta Document",
          accept: { "application/octet-stream": [".vekta"] },
        },
      ],
    });
    return handles[0] ?? null;
  } catch (err) {
    if (isAbortError(err)) return null;
    throw err;
  }
}

export async function fingerprintOf(handle: FsHandleLike): Promise<FileFingerprint> {
  const file = await handle.getFile();
  return { size: file.size, lastModified: file.lastModified };
}

/** True when read/write permission is granted (prompting if needed). */
export async function ensureWritePermission(handle: FsHandleLike): Promise<boolean> {
  try {
    let state = await handle.queryPermission({ mode: "readwrite" });
    if (state === "granted") return true;
    if (state === "prompt") {
      state = await handle.requestPermission({ mode: "readwrite" });
      return state === "granted";
    }
    return false;
  } catch {
    return false;
  }
}

/** Writes all bytes and closes; resolves only after durable close. */
export async function writeToHandle(handle: FsHandleLike, bytes: Uint8Array): Promise<void> {
  const writable = await handle.createWritable();
  await writable.write(bytes as unknown as BufferSource);
  await writable.close();
}

// --- IndexedDB handle store (keyed by document ID) -------------------

const IDB_DB = "vekta-web";
const IDB_VERSION = 2;
const IDB_STORE = "files";

function openFilesDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(IDB_DB, IDB_VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains("autosave")) db.createObjectStore("autosave");
      if (!db.objectStoreNames.contains(IDB_STORE)) db.createObjectStore(IDB_STORE);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

const memoryBindings = new Map<string, StoredFileBinding>();

export async function getStoredBinding(documentId: string): Promise<StoredFileBinding | null> {
  const mem = memoryBindings.get(documentId);
  if (mem) return mem;
  try {
    const db = await openFilesDb();
    const value = await new Promise<unknown>((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, "readonly");
      const req = tx.objectStore(IDB_STORE).get(documentId);
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    db.close();
    if (value && typeof value === "object") {
      const v = value as Partial<StoredFileBinding>;
      if (v.handle && typeof v.size === "number" && typeof v.lastModified === "number") {
        const binding = v as StoredFileBinding;
        memoryBindings.set(documentId, binding);
        return binding;
      }
    }
    return null;
  } catch {
    return null;
  }
}

export async function storeBinding(documentId: string, binding: StoredFileBinding): Promise<void> {
  memoryBindings.set(documentId, binding);
  try {
    const db = await openFilesDb();
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, "readwrite");
      tx.objectStore(IDB_STORE).put(binding, documentId);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
    db.close();
  } catch {
    // Persistence of the binding is best-effort: the in-memory binding
    // above keeps this session prompt-free; worst case a later session
    // re-prompts via the picker. Never fail a completed save for this.
  }
}

export async function clearBinding(documentId: string): Promise<void> {
  memoryBindings.delete(documentId);
  try {
    const db = await openFilesDb();
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, "readwrite");
      tx.objectStore(IDB_STORE).delete(documentId);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
    db.close();
  } catch {
    // Best-effort: bindings are keyed by document ID, stale entries
    // for dead documents are inert.
  }
}
