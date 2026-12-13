import { MAX_BROWSER_ARCHIVE_BYTES } from "@/lib/browserFiles";
import {
  browserStorageHealth,
  detectPlatform,
  reportBrowserStorageHealth,
  type BrowserStorageKind,
} from "@/lib/platform";

/**
 * Experimental browser persistence (Phase 3W): a single autosave
 * archive slot backed by OPFS when available, else IndexedDB.
 * This is NOT the qualified native recovery journal — it stores
 * whole-archive snapshots written by the debounced browser
 * autosave and restores them on boot. Full browser journal
 * recovery remains follow-up work; the UI labels this honestly.
 */
const OPFS_FILE = "vekta-autosave.vekta";
const IDB_DB = "vekta-web";
const IDB_STORE = "autosave";
const IDB_KEY = "doc";

async function saveToOpfs(bytes: Uint8Array): Promise<boolean> {
  try {
    const root = await navigator.storage.getDirectory();
    const handle = await root.getFileHandle(OPFS_FILE, { create: true });
    const writable = await handle.createWritable();
    await writable.write(bytes as unknown as BufferSource);
    await writable.close();
    return true;
  } catch {
    return false;
  }
}

async function loadFromOpfs(): Promise<Uint8Array | null> {
  try {
    const root = await navigator.storage.getDirectory();
    const handle = await root.getFileHandle(OPFS_FILE);
    const file = await handle.getFile();
    // Ingress bound (M02.9 P5): reject from metadata before reading;
    // an oversized stored snapshot is removed so it is not retried.
    if (file.size > MAX_BROWSER_ARCHIVE_BYTES) {
      try {
        await root.removeEntry(OPFS_FILE);
      } catch {
        // Best-effort removal.
      }
      return null;
    }
    return new Uint8Array(await file.arrayBuffer());
  } catch {
    return null;
  }
}

async function clearOpfs(): Promise<void> {
  try {
    const root = await navigator.storage.getDirectory();
    await root.removeEntry(OPFS_FILE);
  } catch {
    // Absent file/directory is fine.
  }
}

function openIdb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(IDB_DB, 1);
    req.onupgradeneeded = () => {
      req.result.createObjectStore(IDB_STORE);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function saveToIdb(bytes: Uint8Array): Promise<boolean> {
  try {
    const db = await openIdb();
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, "readwrite");
      tx.objectStore(IDB_STORE).put(bytes.buffer, IDB_KEY);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
    db.close();
    return true;
  } catch {
    return false;
  }
}

async function loadFromIdb(): Promise<Uint8Array | null> {
  try {
    const db = await openIdb();
    const value = await new Promise<unknown>((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, "readonly");
      const req = tx.objectStore(IDB_STORE).get(IDB_KEY);
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    db.close();
    return value instanceof ArrayBuffer ? new Uint8Array(value) : null;
  } catch {
    return null;
  }
}

async function clearIdb(): Promise<void> {
  try {
    const db = await openIdb();
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, "readwrite");
      tx.objectStore(IDB_STORE).delete(IDB_KEY);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
    db.close();
  } catch {
    // Best-effort clear.
  }
}

// Serialized operation chain (M02.9 P3): saves, loads, and clears can
// never interleave — a clear queued after a write always wins, and a
// write queued after a clear always lands after it.
let storageChain: Promise<unknown> = Promise.resolve();
function enqueueStorage<T>(fn: () => Promise<T>): Promise<T> {
  const run = storageChain.then(fn, fn);
  storageChain = run.then(
    () => undefined,
    () => undefined,
  );
  return run;
}

function kindOrder(): BrowserStorageKind[] {
  const preferred = browserStorageHealth();
  const detected = detectPlatform().persistentStorage;
  const head = preferred !== "none" ? preferred : detected;
  const order: BrowserStorageKind[] = [];
  if (head === "opfs" || head === "indexeddb") order.push(head);
  if (head !== "indexeddb" && detected !== "none") order.push("indexeddb");
  if (head !== "opfs" && detectPlatform().persistentStorage === "opfs") order.push("opfs");
  return [...new Set(order)];
}

export async function saveBrowserAutosave(bytes: Uint8Array): Promise<boolean> {
  return enqueueStorage(async () => {
    for (const kind of kindOrder()) {
      const ok = kind === "opfs" ? await saveToOpfs(bytes) : await saveToIdb(bytes);
      if (ok) {
        reportBrowserStorageHealth(kind);
        return true;
      }
    }
    reportBrowserStorageHealth("none");
    return false;
  });
}

export async function loadBrowserAutosave(): Promise<Uint8Array | null> {
  return enqueueStorage(async () => {
    for (const kind of kindOrder()) {
      const data = kind === "opfs" ? await loadFromOpfs() : await loadFromIdb();
      if (data) {
        reportBrowserStorageHealth(kind);
        return data;
      }
    }
    return null;
  });
}

export async function clearBrowserAutosave(): Promise<void> {
  return enqueueStorage(async () => {
    for (const kind of kindOrder()) {
      if (kind === "opfs") await clearOpfs();
      else await clearIdb();
    }
  });
}
