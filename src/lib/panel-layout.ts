export const TOOL_STRIP_WIDTH = 44;
export const MIN_CANVAS_WIDTH = 320;

export const DEFAULT_LAYERS_WIDTH = 224;
export const MIN_LAYERS_WIDTH = 180;
export const MAX_LAYERS_WIDTH = 420;

export const DEFAULT_INSPECTOR_WIDTH = 256;
export const MIN_INSPECTOR_WIDTH = 220;
export const MAX_INSPECTOR_WIDTH = 460;

export const LAYERS_WIDTH_STORAGE_KEY = "vekta.ui.layersWidth";
export const INSPECTOR_WIDTH_STORAGE_KEY = "vekta.ui.inspectorWidth";

export function clampNumber(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.max(min, Math.min(max, value));
}

export function readStoredPanelWidth(
  key: string,
  fallback: number,
  min: number,
  max: number,
): number {
  if (typeof window === "undefined") return fallback;
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    const parsed = Number.parseFloat(raw);
    if (!Number.isFinite(parsed)) return fallback;
    return Math.round(clampNumber(parsed, min, max));
  } catch {
    return fallback;
  }
}

export function writeStoredPanelWidth(key: string, width: number): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(key, String(Math.round(width)));
  } catch {
    // Ignore storage quota or private browsing errors
  }
}

export interface PanelWidthInputs {
  preferredLayers: number;
  preferredInspector: number;
  workspaceWidth: number;
}

export interface ResolvedPanelWidths {
  layersWidth: number;
  inspectorWidth: number;
  maxLayersForDrag: number;
  maxInspectorForDrag: number;
}

/**
 * Resolves effective sidebar widths from saved user preferences and current workspace width.
 * Temporarily squeezes panels when the window narrows so the center canvas always keeps at least
 * `MIN_CANVAS_WIDTH` without mutating stored preferences, restoring them when space returns.
 */
export function resolvePanelWidths({
  preferredLayers,
  preferredInspector,
  workspaceWidth,
}: PanelWidthInputs): ResolvedPanelWidths {
  const prefL = Math.round(clampNumber(preferredLayers, MIN_LAYERS_WIDTH, MAX_LAYERS_WIDTH));
  const prefI = Math.round(
    clampNumber(preferredInspector, MIN_INSPECTOR_WIDTH, MAX_INSPECTOR_WIDTH),
  );

  if (!Number.isFinite(workspaceWidth) || workspaceWidth <= 0) {
    return {
      layersWidth: prefL,
      inspectorWidth: prefI,
      maxLayersForDrag: MAX_LAYERS_WIDTH,
      maxInspectorForDrag: MAX_INSPECTOR_WIDTH,
    };
  }

  // Reserve tool strip (44px), two 1px dividers (2px), and minimum center canvas (320px).
  const availableForSidebars = Math.max(
    0,
    Math.floor(workspaceWidth - TOOL_STRIP_WIDTH - 2 - MIN_CANVAS_WIDTH),
  );

  let layersWidth = prefL;
  let inspectorWidth = prefI;

  if (prefL + prefI > availableForSidebars) {
    const excess = prefL + prefI - availableForSidebars;
    const slackL = Math.max(0, prefL - MIN_LAYERS_WIDTH);
    const slackI = Math.max(0, prefI - MIN_INSPECTOR_WIDTH);
    const totalSlack = slackL + slackI;

    if (totalSlack >= excess && totalSlack > 0) {
      const cutL = Math.round((excess * slackL) / totalSlack);
      layersWidth = Math.max(MIN_LAYERS_WIDTH, prefL - cutL);
      inspectorWidth = Math.max(
        MIN_INSPECTOR_WIDTH,
        Math.min(prefI, availableForSidebars - layersWidth),
      );
      if (layersWidth + inspectorWidth > availableForSidebars) {
        layersWidth = Math.max(MIN_LAYERS_WIDTH, availableForSidebars - inspectorWidth);
      }
    } else if (availableForSidebars > 0) {
      // Viewport is narrower than MIN_LAYERS_WIDTH + MIN_INSPECTOR_WIDTH + 320 + chrome.
      const ratio = MIN_LAYERS_WIDTH / (MIN_LAYERS_WIDTH + MIN_INSPECTOR_WIDTH);
      layersWidth = Math.floor(availableForSidebars * ratio);
      inspectorWidth = Math.max(0, availableForSidebars - layersWidth);
    } else {
      layersWidth = 0;
      inspectorWidth = 0;
    }
  }

  const maxLayersForDrag = Math.max(
    MIN_LAYERS_WIDTH,
    Math.min(MAX_LAYERS_WIDTH, Math.floor(availableForSidebars - inspectorWidth)),
  );
  const maxInspectorForDrag = Math.max(
    MIN_INSPECTOR_WIDTH,
    Math.min(MAX_INSPECTOR_WIDTH, Math.floor(availableForSidebars - layersWidth)),
  );

  return {
    layersWidth,
    inspectorWidth,
    maxLayersForDrag,
    maxInspectorForDrag,
  };
}
