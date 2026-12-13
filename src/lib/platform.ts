import { isTauriRuntime } from "@/lib/tauri-bridge";

/**
 * Platform abstraction for Tauri desktop vs browser (Phase 3W).
 * The Tauri implementation remains authoritative on desktop; the
 * browser surface is capability-detected with honest fallbacks and
 * no silent feature claims.
 */
export type BrowserStorageKind = "opfs" | "indexeddb" | "none";

export interface PlatformCapabilities {
  isTauri: boolean;
  /** Native file dialogs (Tauri) vs browser file input + download. */
  fileDialogs: "native" | "browser";
  /** Where browser autosave persistence can live (native uses recovery). */
  persistentStorage: BrowserStorageKind | "native";
  /** Secure-context WebGPU presence (adapter availability is separate). */
  webgpu: boolean;
}

let cached: PlatformCapabilities | null = null;

export function detectPlatform(): PlatformCapabilities {
  if (cached) return cached;
  const tauri = isTauriRuntime();
  const nav = typeof navigator !== "undefined" ? (navigator as Navigator) : null;
  const hasOpfs = Boolean(nav?.storage && typeof nav.storage.getDirectory === "function");
  const hasIdb = typeof indexedDB !== "undefined";
  cached = {
    isTauri: tauri,
    fileDialogs: tauri ? "native" : "browser",
    persistentStorage: tauri ? "native" : hasOpfs ? "opfs" : hasIdb ? "indexeddb" : "none",
    webgpu: Boolean(nav && "gpu" in nav),
  };
  return cached;
}

/** Effective browser storage backend after runtime health probing
 * (M02.9 P3): starts at the detected capability and demotes when a
 * real write fails, so labels always reflect the working backend. */
let effectiveBrowserStorage: BrowserStorageKind | null = null;

export function reportBrowserStorageHealth(kind: BrowserStorageKind): void {
  effectiveBrowserStorage = kind;
}

export function browserStorageHealth(): BrowserStorageKind {
  if (effectiveBrowserStorage !== null) return effectiveBrowserStorage;
  const caps = detectPlatform();
  return caps.persistentStorage === "native" ? "none" : caps.persistentStorage;
}

/** Honest header/diagnostics label for where persistence lives. */
export function platformStorageLabel(): string {
  const caps = detectPlatform();
  if (caps.persistentStorage === "native") return "Native recovery";
  switch (browserStorageHealth()) {
    case "opfs":
      return "Browser autosave (OPFS, experimental)";
    case "indexeddb":
      return "Browser autosave (IndexedDB, experimental)";
    case "none":
      return "Browser storage unavailable — downloads only";
  }
}

/** Test seam: clear the memoized detection (not used in production paths). */
export function resetPlatformCacheForTests(): void {
  cached = null;
}
