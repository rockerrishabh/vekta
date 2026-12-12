import { detectPlatform } from "@/lib/platform";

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

export async function saveBrowserAutosave(bytes: Uint8Array): Promise<boolean> {
  const kind = detectPlatform().persistentStorage;
  if (kind === "opfs") return saveToOpfs(bytes);
  if (kind === "indexeddb") return saveToIdb(bytes);
  return false;
}

export async function loadBrowserAutosave(): Promise<Uint8Array | null> {
  const kind = detectPlatform().persistentStorage;
  if (kind === "opfs") return loadFromOpfs();
  if (kind === "indexeddb") return loadFromIdb();
  return null;
}

export async function clearBrowserAutosave(): Promise<void> {
  const kind = detectPlatform().persistentStorage;
  if (kind === "opfs") await clearOpfs();
  else if (kind === "indexeddb") await clearIdb();
}
