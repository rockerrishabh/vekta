import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface OpenDocumentPayload {
  path: string;
  title: string;
  document_json: string;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
  file_fingerprint: string;
}

export interface SavedVektaFile {
  path: string;
  title: string;
  saved_revision: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
}

export type SaveVektaOutcome =
  | { status: "conflict"; current_fingerprint: string | null }
  | { status: "saved"; saved: SavedVektaFile; fingerprint: string }
  | {
      status: "saved_with_recovery_warning";
      saved: SavedVektaFile;
      fingerprint: string;
      warning: string;
    };

export interface PendingRecoveryPayload {
  document_id: string;
  file_path: string | null;
  bundle_json: string;
  kind: "full" | "degraded";
  degraded_reason: string | null;
  original_document_id: string | null;
  original_revision: number | null;
  original_snapshot_sha256: string | null;
}

export async function retireOriginalRecoveryNative(params: {
  documentId: string;
  snapshotSha256: string;
  newDocumentId: string;
}): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_retire_original", {
    documentId: params.documentId,
    snapshotSha256: params.snapshotSha256,
    newDocumentId: params.newDocumentId,
  });
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function pickOpenVektaPath(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return invoke<string | null>("pick_open_vekta_path");
}

export async function pickSaveVektaPath(defaultName: string): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return invoke<string | null>("pick_save_vekta_path", { defaultName });
}

export async function saveVektaDocumentNative(params: {
  path: string;
  documentJson: string;
  snapshotJson: string;
  existingCreatedAt: number | null;
  generation: string;
  expectedFingerprint: string | null;
  overwriteConfirmed: boolean;
  overwriteFingerprint: string | null;
}): Promise<SaveVektaOutcome> {
  return invoke<SaveVektaOutcome>("save_vekta_document", {
    path: params.path,
    documentJson: params.documentJson,
    snapshotJson: params.snapshotJson,
    existingCreatedAt: params.existingCreatedAt,
    generation: params.generation,
    expectedFingerprint: params.expectedFingerprint,
    overwriteConfirmed: params.overwriteConfirmed,
    overwriteFingerprint: params.overwriteFingerprint,
  });
}

export async function openVektaDocumentNative(path: string): Promise<OpenDocumentPayload> {
  return invoke<OpenDocumentPayload>("open_vekta_document", { path });
}

export async function recoveryActivateSessionNative(
  documentId: string,
  generation: string,
  filePath: string | null,
  resetRecovery = false,
): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_activate_session", {
    documentId,
    generation,
    filePath,
    resetRecovery,
  });
}

export async function recoveryInitSnapshotNative(
  snapshotJson: string,
  generation: string,
): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_init_snapshot", { snapshotJson, generation });
}

export async function recoveryAppendRecordsNative(
  documentId: string,
  generation: string,
  recordsJson: string,
): Promise<number> {
  if (!isTauriRuntime()) return 0;
  return invoke<number>("recovery_append_records", { documentId, generation, recordsJson });
}

export async function recoveryCompactCheckpointNative(
  generation: string,
  checkpointRevision: number,
  snapshotJson: string,
): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("recovery_compact_checkpoint", {
    generation,
    checkpointRevision,
    snapshotJson,
  });
}

export async function recoveryRetireDocumentNative(
  documentId: string,
  generation: string,
): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_retire_document", { documentId, generation });
}

/**
 * Retires the previous document's recovery after a document switch has
 * completed (new document loaded and its session activated). M02.9 P6:
 * retiring before the load destroyed the previous recovery evidence
 * when the load then failed; retiring after activation is safe because
 * the native store preserves the successor's active metadata.
 */
export async function recoveryRetirePreviousAfterSwitchNative(
  documentId: string,
  generation: string,
): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("recovery_retire_previous_after_switch", { documentId, generation });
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
