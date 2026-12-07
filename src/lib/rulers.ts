export const RULER_THICKNESS = 20;

export interface CameraSnapshot {
  pan_x: number;
  pan_y: number;
  zoom: number;
  dpr: number;
  css_width: number;
  css_height: number;
  min_zoom: number;
  max_zoom: number;
}

export interface RulerStep {
  major: number;
  subdivisions: number;
}

/** Picks a clean 1/2/5×10^n major tick interval keeping labels ~72+ CSS px apart. */
export function pickRulerStep(zoom: number, minMajorSpacingPx = 72): RulerStep {
  const safeZoom = Math.max(zoom, 1e-4);
  const rawStep = minMajorSpacingPx / safeZoom;
  const exp = Math.floor(Math.log10(rawStep));
  const base = 10 ** exp;
  const normalized = rawStep / base;

  if (normalized <= 1) {
    return { major: base, subdivisions: 5 };
  }
  if (normalized <= 2) {
    return { major: 2 * base, subdivisions: 4 };
  }
  if (normalized <= 5) {
    return { major: 5 * base, subdivisions: 5 };
  }
  return { major: 10 * base, subdivisions: 5 };
}

export function formatRulerLabel(value: number, majorStep: number): string {
  if (Math.abs(value) < 1e-9) return "0";
  if (majorStep >= 1) {
    return String(Math.round(value));
  }
  const decimals = Math.min(4, Math.max(1, Math.ceil(-Math.log10(majorStep))));
  return value.toFixed(decimals);
}

export function normalizeWheelDelta(
  e: Pick<WheelEvent, "deltaX" | "deltaY" | "deltaMode">,
  viewportHeightCss: number,
): { dx: number; dy: number } {
  let scale = 1;
  if (e.deltaMode === 1) {
    scale = 16;
  } else if (e.deltaMode === 2) {
    scale = Math.max(100, viewportHeightCss);
  }
  return {
    dx: e.deltaX * scale,
    dy: e.deltaY * scale,
  };
}

export function wheelZoomFactor(deltaY: number): number {
  const clampedDelta = Math.max(-250, Math.min(250, deltaY));
  return Math.exp(-clampedDelta * 0.0025);
}

/** Draws crisp HiDPI horizontal or vertical ruler ticks, page span, and cursor indicator. */
export function drawRuler(
  canvas: HTMLCanvasElement,
  orientation: "horizontal" | "vertical",
  spanCss: number,
  panCss: number,
  zoom: number,
  pageExtentDoc: number,
  cursorCss: number | null,
  dpr: number,
): void {
  if (spanCss <= 0 || zoom <= 0) return;

  const safeDpr = Math.max(1, Math.min(4, dpr));
  const wCss = orientation === "horizontal" ? spanCss : RULER_THICKNESS;
  const hCss = orientation === "horizontal" ? RULER_THICKNESS : spanCss;
  const wPx = Math.max(1, Math.round(wCss * safeDpr));
  const hPx = Math.max(1, Math.round(hCss * safeDpr));

  if (canvas.width !== wPx || canvas.height !== hPx) {
    canvas.width = wPx;
    canvas.height = hPx;
  }

  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  ctx.save();
  ctx.setTransform(safeDpr, 0, 0, safeDpr, 0, 0);

  // Ruler background
  ctx.fillStyle = "#111114";
  ctx.fillRect(0, 0, wCss, hCss);

  // Subtle highlight for active page extent [0..pageExtentDoc]
  const pageStartCss = Math.max(0, panCss);
  const pageEndCss = Math.min(spanCss, panCss + pageExtentDoc * zoom);
  if (pageEndCss > pageStartCss) {
    ctx.fillStyle = "rgba(255, 255, 255, 0.045)";
    if (orientation === "horizontal") {
      ctx.fillRect(pageStartCss, 0, pageEndCss - pageStartCss, RULER_THICKNESS);
    } else {
      ctx.fillRect(0, pageStartCss, RULER_THICKNESS, pageEndCss - pageStartCss);
    }
  }

  const { major, subdivisions } = pickRulerStep(zoom);
  const minorStep = major / subdivisions;
  const minDoc = -panCss / zoom;
  const maxDoc = (spanCss - panCss) / zoom;
  const startIndex = Math.floor(minDoc / minorStep) - 1;
  const endIndex = Math.ceil(maxDoc / minorStep) + 1;

  ctx.font = "9px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";
  ctx.fillStyle = "#71717a";

  for (let i = startIndex; i <= endIndex; i++) {
    const docVal = i * minorStep;
    const screenPos = panCss + docVal * zoom;
    if (screenPos < -1 || screenPos > spanCss + 1) continue;

    const isMajor = ((i % subdivisions) + subdivisions) % subdivisions === 0;
    const aligned = Math.floor(screenPos) + 0.5;
    const tickLen = isMajor ? 8 : 4;

    ctx.strokeStyle = isMajor ? "rgba(161, 161, 170, 0.55)" : "rgba(161, 161, 170, 0.25)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    if (orientation === "horizontal") {
      ctx.moveTo(aligned, RULER_THICKNESS - tickLen);
      ctx.lineTo(aligned, RULER_THICKNESS);
      ctx.stroke();

      if (isMajor) {
        ctx.textAlign = "left";
        ctx.textBaseline = "top";
        ctx.fillText(formatRulerLabel(docVal, major), Math.round(screenPos) + 3, 2);
      }
    } else {
      ctx.moveTo(RULER_THICKNESS - tickLen, aligned);
      ctx.lineTo(RULER_THICKNESS, aligned);
      ctx.stroke();

      if (isMajor) {
        ctx.save();
        ctx.translate(2, Math.round(screenPos) - 3);
        ctx.rotate(-Math.PI / 2);
        ctx.textAlign = "left";
        ctx.textBaseline = "top";
        ctx.fillText(formatRulerLabel(docVal, major), 0, 0);
        ctx.restore();
      }
    }
  }

  // Cursor position tick
  if (cursorCss !== null && cursorCss >= 0 && cursorCss <= spanCss) {
    const alignedCursor = Math.floor(cursorCss) + 0.5;
    ctx.strokeStyle = "#3b82f6";
    ctx.lineWidth = 1;
    ctx.beginPath();
    if (orientation === "horizontal") {
      ctx.moveTo(alignedCursor, 0);
      ctx.lineTo(alignedCursor, RULER_THICKNESS);
    } else {
      ctx.moveTo(0, alignedCursor);
      ctx.lineTo(RULER_THICKNESS, alignedCursor);
    }
    ctx.stroke();
  }

  // Divider border adjacent to canvas
  ctx.strokeStyle = "#27272a";
  ctx.lineWidth = 1;
  ctx.beginPath();
  if (orientation === "horizontal") {
    ctx.moveTo(0, RULER_THICKNESS - 0.5);
    ctx.lineTo(spanCss, RULER_THICKNESS - 0.5);
  } else {
    ctx.moveTo(RULER_THICKNESS - 0.5, 0);
    ctx.lineTo(RULER_THICKNESS - 0.5, spanCss);
  }
  ctx.stroke();

  ctx.restore();
}
