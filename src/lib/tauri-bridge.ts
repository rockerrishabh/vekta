import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

export interface OpenDocumentPayload {
  path: string;
  title: string;
  document_json: string;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
}

export interface SavedVektaFile {
  path: string;
  title: string;
  saved_revision: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
}

export interface PendingRecoveryPayload {
  document_id: string;
  file_path: string | null;
  bundle_json: string;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function pickOpenVektaPath(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    title: "Open Vekta File",
    multiple: false,
    directory: false,
    filters: [{ name: "Vekta Document", extensions: ["vekta"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickSaveVektaPath(defaultName: string): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const sanitized = defaultName.endsWith(".vekta") ? defaultName : `${defaultName}.vekta`;
  const selected = await saveDialog({
    title: "Save Vekta File",
    defaultPath: sanitized,
    filters: [{ name: "Vekta Document", extensions: ["vekta"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export async function saveVektaDocumentNative(params: {
  path: string;
  documentJson: string;
  snapshotJson: string;
  existingCreatedAt: number | null;
}): Promise<SavedVektaFile> {
  return invoke<SavedVektaFile>("save_vekta_document", {
    path: params.path,
    documentJson: params.documentJson,
    snapshotJson: params.snapshotJson,
    existingCreatedAt: params.existingCreatedAt,
  });
}

export async function openVektaDocumentNative(path: string): Promise<OpenDocumentPayload> {
  return invoke<OpenDocumentPayload>("open_vekta_document", { path });
}

export async function recoveryInitSnapshotNative(snapshotJson: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_init_snapshot", { snapshotJson });
}

export async function recoveryAppendRecordsNative(
  documentId: string,
  recordsJson: string,
): Promise<number> {
  if (!isTauriRuntime()) return 0;
  return invoke<number>("recovery_append_records", { documentId, recordsJson });
}

export async function recoveryRetireDocumentNative(documentId: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_retire_document", { documentId });
}

export async function recoveryCheckPendingNative(): Promise<PendingRecoveryPayload | null> {
  if (!isTauriRuntime()) return null;
  return invoke<PendingRecoveryPayload | null>("recovery_check_pending");
}

export async function armCloseGuardNative(armed: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("arm_close_guard", { armed });
}

export async function confirmCloseWindowNative(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("confirm_close_window");
}

export async function setWindowTitleNative(title: string): Promise<void> {
  if (!isTauriRuntime()) {
    document.title = title;
    return;
  }
  await getCurrentWindow().setTitle(title);
}

export async function onCloseRequestedNative(handler: () => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen("vekta://close-requested", handler);
}
