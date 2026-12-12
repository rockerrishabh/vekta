import { ArrowLeftRight } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  FRAME_PRESET_CATEGORIES,
  FRAME_PRESETS,
  findFramePreset,
  type FramePreset,
} from "@/lib/framePresets";

type Orientation = "portrait" | "landscape";

function orientedDims(
  preset: FramePreset,
  orientation: Orientation,
): { width: number; height: number } {
  if (orientation === "landscape" && preset.width !== preset.height) {
    return { width: preset.height, height: preset.width };
  }
  return { width: preset.width, height: preset.height };
}

/**
 * Frame preset browser shown in the inspector while the Frame tool is
 * active (Phase 3). Creation is one-click per preset; custom sizes use
 * the numeric fields below. Orientation swaps preset dimensions.
 */
export function FramePresetBrowser({
  onCreatePreset,
}: {
  onCreatePreset: (width: number, height: number, name?: string) => void;
}) {
  const [orientation, setOrientation] = useState<Orientation>("portrait");
  const [customW, setCustomW] = useState("1440");
  const [customH, setCustomH] = useState("900");
  const customWidth = Number.parseFloat(customW);
  const customHeight = Number.parseFloat(customH);
  const customValid =
    Number.isFinite(customWidth) &&
    Number.isFinite(customHeight) &&
    customWidth > 0 &&
    customHeight > 0;

  return (
    <section aria-label="Frame presets" className="space-y-2 border-b border-border px-3 py-3">
      <div className="flex items-center justify-between">
        <h2 className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
          Frame presets
        </h2>
        <div className="flex gap-1" role="group" aria-label="Preset orientation">
          {(["portrait", "landscape"] as const).map((o) => (
            <Button
              key={o}
              type="button"
              variant={orientation === o ? "activeTool" : "ghost"}
              size="sm"
              className="h-6 px-2 text-[11px] capitalize"
              aria-pressed={orientation === o}
              onClick={() => setOrientation(o)}
            >
              {o}
            </Button>
          ))}
        </div>
      </div>

      {FRAME_PRESET_CATEGORIES.map((category) => (
        <div key={category}>
          <div className="px-1 pb-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground">
            {category}
          </div>
          <div className="space-y-0.5">
            {FRAME_PRESETS.filter((p) => p.category === category).map((preset) => {
              const dims = orientedDims(preset, orientation);
              return (
                <button
                  key={preset.id}
                  type="button"
                  className="flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-xs hover:bg-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring cursor-pointer"
                  onClick={() => onCreatePreset(dims.width, dims.height, preset.name)}
                >
                  <span>{preset.name}</span>
                  <span className="text-muted-foreground tabular-nums">
                    {dims.width} × {dims.height}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      ))}

      <div>
        <div className="px-1 pb-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground">
          Custom
        </div>
        <div className="flex items-center gap-1.5 px-1">
          <Input
            type="number"
            step="any"
            min={1}
            aria-label="Custom frame width"
            value={customW}
            onChange={(e) => setCustomW(e.target.value)}
            className="h-7"
          />
          <span className="text-muted-foreground">×</span>
          <Input
            type="number"
            step="any"
            min={1}
            aria-label="Custom frame height"
            value={customH}
            onChange={(e) => setCustomH(e.target.value)}
            className="h-7"
          />
          <Button
            type="button"
            variant="outline"
            size="icon"
            className="h-7 w-7 shrink-0"
            aria-label="Swap custom dimensions"
            title="Swap width and height"
            onClick={() => {
              setCustomW(customH);
              setCustomH(customW);
            }}
          >
            <ArrowLeftRight className="size-3.5" />
          </Button>
        </div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="mt-1.5 h-7 w-full text-[11px]"
          disabled={!customValid}
          onClick={() => onCreatePreset(customWidth, customHeight)}
        >
          Create custom frame
        </Button>
      </div>
    </section>
  );
}

/**
 * Preset selector for an existing frame: applying a preset resizes the
 * frame in place (same node identity; children's local poses are
 * preserved by the existing resize semantics).
 */
export function FramePresetSelect({
  width,
  height,
  disabled,
  onApply,
}: {
  width: number;
  height: number;
  disabled?: boolean;
  onApply: (width: number, height: number) => void;
}) {
  const matched = findFramePreset(width, height);
  const swapped =
    matched !== null &&
    matched.width === height &&
    matched.height === width &&
    matched.width !== matched.height;
  return (
    <div className="flex items-center gap-1.5">
      <select
        aria-label="Frame preset"
        disabled={disabled}
        value={matched ? matched.id : "custom"}
        onChange={(e) => {
          const preset = FRAME_PRESETS.find((p) => p.id === e.target.value);
          if (!preset) return;
          if (swapped) {
            onApply(preset.height, preset.width);
          } else {
            onApply(preset.width, preset.height);
          }
        }}
        className="h-7 min-w-0 flex-1 rounded border border-input bg-background px-1.5 text-xs text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
      >
        <option value="custom">Custom size</option>
        {FRAME_PRESET_CATEGORIES.map((category) => (
          <optgroup key={category} label={category}>
            {FRAME_PRESETS.filter((p) => p.category === category).map((preset) => (
              <option key={preset.id} value={preset.id}>
                {preset.name} ({preset.width} × {preset.height})
              </option>
            ))}
          </optgroup>
        ))}
      </select>
      <Button
        type="button"
        variant="outline"
        size="icon"
        className="h-7 w-7 shrink-0"
        disabled={disabled}
        aria-label="Swap frame width and height"
        title="Swap width and height"
        onClick={() => onApply(height, width)}
      >
        <ArrowLeftRight className="size-3.5" />
      </Button>
    </div>
  );
}
