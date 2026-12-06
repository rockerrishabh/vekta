import type { RgbaColor } from "@/generated/editor-command";

export function rgbaToHexOpaque(color: RgbaColor): string {
  const hex = (n: number) =>
    Math.max(0, Math.min(255, Math.round(n)))
      .toString(16)
      .padStart(2, "0");
  return `#${hex(color.r)}${hex(color.g)}${hex(color.b)}`.toUpperCase();
}

export function rgbaToHex(color: RgbaColor): string {
  const base = rgbaToHexOpaque(color);
  const a = Math.max(0, Math.min(255, Math.round(color.a)));
  if (a === 255) {
    return base;
  }
  return `${base}${a.toString(16).padStart(2, "0").toUpperCase()}`;
}

export function sameRgba(a: RgbaColor, b: RgbaColor): boolean {
  return a.r === b.r && a.g === b.g && a.b === b.b && a.a === b.a;
}

export function hexToRgba(input: string): RgbaColor | null {
  const raw = input.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{3}$/.test(raw)) {
    return {
      r: parseInt(raw[0] + raw[0], 16),
      g: parseInt(raw[1] + raw[1], 16),
      b: parseInt(raw[2] + raw[2], 16),
      a: 255,
    };
  }
  if (/^[0-9a-fA-F]{6}$/.test(raw)) {
    return {
      r: parseInt(raw.slice(0, 2), 16),
      g: parseInt(raw.slice(2, 4), 16),
      b: parseInt(raw.slice(4, 6), 16),
      a: 255,
    };
  }
  if (/^[0-9a-fA-F]{8}$/.test(raw)) {
    return {
      r: parseInt(raw.slice(0, 2), 16),
      g: parseInt(raw.slice(2, 4), 16),
      b: parseInt(raw.slice(4, 6), 16),
      a: parseInt(raw.slice(6, 8), 16),
    };
  }
  return null;
}

export const CURATED_SWATCHES = [
  "#3B82F6",
  "#6366F1",
  "#10B981",
  "#F59E0B",
  "#EF4444",
  "#EC4899",
  "#18181B",
  "#F4F4F5",
] as const;
