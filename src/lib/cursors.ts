export type CanvasCursorKind =
  | "arrow"
  | "crosshair"
  | "move"
  | "resize"
  | "rotate"
  | "hand_open"
  | "hand_closed"
  | "col_resize"
  | "row_resize";

export type CursorTone = "black" | "white";

export interface CanvasCursorState {
  kind: CanvasCursorKind;
  angle_deg: number;
  tone: CursorTone;
  surface_hex: string;
  css_cursor: string;
}

const cursorCache = new Map<string, string>();

function quantizeAngle(angleDeg: number, period: number): number {
  const safe = Number.isFinite(angleDeg) ? angleDeg : 0;
  const wrapped = ((safe % period) + period) % period;
  return (Math.round(wrapped / 2) * 2) % period;
}

function buildSvgCursor(
  kind: CanvasCursorKind,
  tone: CursorTone,
  angleDeg: number,
  fallback: string,
): string {
  const fg = tone === "black" ? "#09090B" : "#FFFFFF";
  const halo = tone === "black" ? "#FFFFFF" : "#09090B";

  let body = "";
  let hotX = 12;
  let hotY = 12;

  switch (kind) {
    case "arrow": {
      hotX = 4;
      hotY = 3;
      const d = "M4.5 2.5 L4.5 18.5 L8.8 14.4 L11.7 20.6 L13.9 19.6 L11.0 13.4 L16.6 13.4 Z";
      body = `<path d="${d}" fill="${fg}" stroke="${halo}" stroke-width="1.35" stroke-linejoin="round"/>`;
      break;
    }
    case "crosshair": {
      const shapes = `<path d="M12 4.5 V9.5 M12 14.5 V19.5 M4.5 12 H9.5 M14.5 12 H19.5" stroke-linecap="round"/>`;
      body = `
        <g stroke="${halo}" stroke-width="3.2" fill="none">${shapes}<circle cx="12" cy="12" r="1.1" fill="${halo}"/></g>
        <g stroke="${fg}" stroke-width="1.5" fill="none">${shapes}<circle cx="12" cy="12" r="0.9" fill="${fg}"/></g>
      `;
      break;
    }
    case "move": {
      const arms = `<path d="M12 4.5 V19.5 M4.5 12 H19.5" stroke-linecap="round"/>`;
      const heads = `
        <path d="M12 3 L9.6 6.4 H14.4 Z"/>
        <path d="M12 21 L9.6 17.6 H14.4 Z"/>
        <path d="M3 12 L6.4 9.6 V14.4 Z"/>
        <path d="M21 12 L17.6 9.6 V14.4 Z"/>
      `;
      body = `
        <g stroke="${halo}" stroke-width="2.8" fill="${halo}" stroke-linejoin="round">${arms}${heads}</g>
        <g stroke="${fg}" stroke-width="1.3" fill="${fg}" stroke-linejoin="round">${arms}${heads}</g>
      `;
      break;
    }
    case "resize": {
      const q = quantizeAngle(angleDeg, 180);
      const inner = `
        <path d="M5.5 12 H18.5" stroke-linecap="round"/>
        <path d="M3.5 12 L7.5 9.2 V14.8 Z"/>
        <path d="M20.5 12 L16.5 9.2 V14.8 Z"/>
      `;
      body = `
        <g transform="rotate(${q} 12 12)">
          <g stroke="${halo}" stroke-width="3" fill="${halo}" stroke-linejoin="round">${inner}</g>
          <g stroke="${fg}" stroke-width="1.4" fill="${fg}" stroke-linejoin="round">${inner}</g>
        </g>
      `;
      break;
    }
    case "rotate": {
      const q = quantizeAngle(angleDeg, 360);
      const arc = `<path d="M7.2 15.6 A6.8 6.8 0 0 1 16.8 8.4" fill="none" stroke-linecap="round"/>`;
      const heads = `
        <path d="M5.4 12.6 L6.8 17.4 L10.4 14.3 Z"/>
        <path d="M18.6 11.4 L17.2 6.6 L13.6 9.7 Z"/>
      `;
      body = `
        <g transform="rotate(${q} 12 12)">
          <g stroke="${halo}" stroke-width="3" fill="${halo}" stroke-linejoin="round">${arc}${heads}</g>
          <g stroke="${fg}" stroke-width="1.45" fill="${fg}" stroke-linejoin="round">${arc}${heads}</g>
        </g>
      `;
      break;
    }
    case "hand_open": {
      const palm =
        "M9 11.5 V6.2 A1 1 0 0 1 11 6.2 V10.5 V5.2 A1 1 0 0 1 13 5.2 V10.5 V6.2 A1 1 0 0 1 15 6.2 V11 V7.8 A1 1 0 0 1 17 7.8 V14.2 C17 17.4 14.8 19.5 12 19.5 C9.4 19.5 7.7 18.1 6.5 16.1 L4.7 13.1 A1.1 1.1 0 0 1 6.4 11.8 L9 13.8 Z";
      body = `<path d="${palm}" fill="${fg}" stroke="${halo}" stroke-width="1.35" stroke-linejoin="round"/>`;
      break;
    }
    case "hand_closed": {
      const fist =
        "M8.5 11.5 V9.5 A1.1 1.1 0 0 1 10.7 9.5 V11 V9.1 A1.1 1.1 0 0 1 12.9 9.1 V11 V9.4 A1.1 1.1 0 0 1 15.1 9.4 V11 V10.2 A1 1 0 0 1 17.1 10.2 V14.6 C17.1 17.5 15 19.5 12.1 19.5 C9.5 19.5 7.5 18 6.4 15.8 L5.3 13.7 A1.1 1.1 0 0 1 7.1 12.5 L8.5 13.6 Z";
      body = `<path d="${fist}" fill="${fg}" stroke="${halo}" stroke-width="1.35" stroke-linejoin="round"/>`;
      break;
    }
    case "col_resize":
    case "row_resize": {
      const rot = kind === "row_resize" ? 90 : 0;
      const shape = `
        <path d="M12 4.5 V19.5" stroke-linecap="round"/>
        <path d="M8.5 12 H4.5 M15.5 12 H19.5" stroke-linecap="round"/>
        <path d="M3 12 L6.2 9.5 V14.5 Z"/>
        <path d="M21 12 L17.8 9.5 V14.5 Z"/>
      `;
      body = `
        <g transform="rotate(${rot} 12 12)">
          <g stroke="${halo}" stroke-width="2.9" fill="${halo}" stroke-linejoin="round">${shape}</g>
          <g stroke="${fg}" stroke-width="1.35" fill="${fg}" stroke-linejoin="round">${shape}</g>
        </g>
      `;
      break;
    }
  }

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">${body}</svg>`;
  return `url("data:image/svg+xml;utf8,${encodeURIComponent(svg)}") ${hotX} ${hotY}, ${fallback}`;
}

export function resolveCanvasCssCursor(state: CanvasCursorState): string {
  const period = state.kind === "rotate" ? 360 : 180;
  const q =
    state.kind === "resize" || state.kind === "rotate" ? quantizeAngle(state.angle_deg, period) : 0;
  const cacheKey = `${state.kind}:${state.tone}:${q}:${state.css_cursor}`;
  const cached = cursorCache.get(cacheKey);
  if (cached) return cached;
  const built = buildSvgCursor(state.kind, state.tone, q, state.css_cursor);
  cursorCache.set(cacheKey, built);
  return built;
}
