/**
 * Versioned frame preset catalog (Phase 3). Single source of truth for
 * preset dimensions; bump FRAME_PRESET_CATALOG_VERSION when entries
 * change semantics. Dimensions are generic design sizes in CSS pixels
 * (not claims about specific current hardware models). Paper sizes
 * convert millimetres at 96 CSS px/inch (1in = 25.4mm), rounded.
 */
export const FRAME_PRESET_CATALOG_VERSION = 1;

export interface FramePreset {
  id: string;
  category: string;
  name: string;
  width: number;
  height: number;
}

export const FRAME_PRESET_CATEGORIES = [
  "Phone",
  "Tablet",
  "Desktop",
  "Laptop",
  "Watch",
  "Presentation",
  "Paper",
  "Social media",
] as const;

export const FRAME_PRESETS: FramePreset[] = [
  // Phone
  { id: "phone-small", category: "Phone", name: "Small phone", width: 360, height: 800 },
  { id: "phone-standard", category: "Phone", name: "Standard phone", width: 390, height: 844 },
  { id: "phone-large", category: "Phone", name: "Large phone", width: 430, height: 932 },
  // Tablet
  { id: "tablet-portrait", category: "Tablet", name: "Tablet portrait", width: 768, height: 1024 },
  {
    id: "tablet-landscape",
    category: "Tablet",
    name: "Tablet landscape",
    width: 1024,
    height: 768,
  },
  // Desktop
  { id: "desktop-fhd", category: "Desktop", name: "Full HD", width: 1920, height: 1080 },
  { id: "desktop-qhd", category: "Desktop", name: "QHD", width: 2560, height: 1440 },
  { id: "desktop-uhd", category: "Desktop", name: "UHD", width: 3840, height: 2160 },
  { id: "desktop-ultrawide", category: "Desktop", name: "Ultrawide", width: 3440, height: 1440 },
  // Laptop
  { id: "laptop-13", category: "Laptop", name: "Laptop 13 inch", width: 1280, height: 800 },
  { id: "laptop-14", category: "Laptop", name: "Laptop 14 inch", width: 1440, height: 900 },
  { id: "laptop-16", category: "Laptop", name: "Laptop 16 inch", width: 1512, height: 982 },
  // Watch (generic sizes)
  { id: "watch-small", category: "Watch", name: "Watch small", width: 396, height: 484 },
  { id: "watch-large", category: "Watch", name: "Watch large", width: 430, height: 514 },
  // Presentation
  {
    id: "presentation-1080p",
    category: "Presentation",
    name: "Presentation 16:9",
    width: 1920,
    height: 1080,
  },
  {
    id: "presentation-720p",
    category: "Presentation",
    name: "Presentation 720p",
    width: 1280,
    height: 720,
  },
  // Paper (mm at 96dpi: px = mm * 96 / 25.4, rounded)
  { id: "paper-a3", category: "Paper", name: "A3", width: 1123, height: 1587 },
  { id: "paper-a4", category: "Paper", name: "A4", width: 794, height: 1123 },
  { id: "paper-a5", category: "Paper", name: "A5", width: 559, height: 794 },
  { id: "paper-letter", category: "Paper", name: "US Letter", width: 816, height: 1056 },
  { id: "paper-legal", category: "Paper", name: "US Legal", width: 816, height: 1344 },
  // Social media
  { id: "social-square", category: "Social media", name: "Square", width: 1080, height: 1080 },
  { id: "social-portrait", category: "Social media", name: "Portrait", width: 1080, height: 1350 },
  { id: "social-story", category: "Social media", name: "Story", width: 1080, height: 1920 },
  { id: "social-landscape", category: "Social media", name: "Landscape", width: 1200, height: 628 },
];

export function findFramePreset(width: number, height: number): FramePreset | null {
  return (
    FRAME_PRESETS.find((p) => p.width === width && p.height === height) ??
    FRAME_PRESETS.find((p) => p.width === height && p.height === width) ??
    null
  );
}
