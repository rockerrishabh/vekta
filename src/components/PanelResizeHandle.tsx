import { useEffect, useRef, useState } from "react";

import { clampNumber } from "@/lib/panel-layout";

interface PanelResizeHandleProps {
  side: "layers" | "inspector";
  label: string;
  currentWidth: number;
  minWidth: number;
  maxWidth: number;
  defaultWidth: number;
  onWidthChange: (nextWidth: number) => void;
  onResetWidth: () => void;
}

export function PanelResizeHandle({
  side,
  label,
  currentWidth,
  minWidth,
  maxWidth,
  defaultWidth,
  onWidthChange,
  onResetWidth,
}: PanelResizeHandleProps) {
  const [dragging, setDragging] = useState(false);
  const dragStartRef = useRef<{ clientX: number; width: number } | null>(null);

  const clampedMax = Math.max(minWidth, maxWidth);

  useEffect(() => {
    if (!dragging) return;
    const handleWindowBlur = () => {
      dragStartRef.current = null;
      setDragging(false);
    };
    window.addEventListener("blur", handleWindowBlur);
    return () => window.removeEventListener("blur", handleWindowBlur);
  }, [dragging]);

  const stopDragging = () => {
    dragStartRef.current = null;
    setDragging(false);
  };

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuemin={minWidth}
      aria-valuemax={clampedMax}
      aria-valuenow={Math.round(currentWidth)}
      data-panel-handle={side}
      tabIndex={0}
      title={`${label} (double-click to reset to ${defaultWidth}px)`}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        dragStartRef.current = { clientX: e.clientX, width: currentWidth };
        setDragging(true);
      }}
      onPointerMove={(e) => {
        const start = dragStartRef.current;
        if (!start) return;
        const delta = side === "layers" ? e.clientX - start.clientX : start.clientX - e.clientX;
        const next = Math.round(clampNumber(start.width + delta, minWidth, clampedMax));
        onWidthChange(next);
      }}
      onPointerUp={(e) => {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
        stopDragging();
      }}
      onPointerCancel={(e) => {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
        stopDragging();
      }}
      onLostPointerCapture={stopDragging}
      onDoubleClick={(e) => {
        e.preventDefault();
        onResetWidth();
      }}
      onKeyDown={(e) => {
        const step = e.shiftKey ? 24 : 8;
        if (e.key === "ArrowLeft") {
          e.preventDefault();
          const delta = side === "layers" ? -step : step;
          onWidthChange(Math.round(clampNumber(currentWidth + delta, minWidth, clampedMax)));
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          const delta = side === "layers" ? step : -step;
          onWidthChange(Math.round(clampNumber(currentWidth + delta, minWidth, clampedMax)));
        } else if (e.key === "Home" || e.key === "Enter") {
          e.preventDefault();
          onResetWidth();
        }
      }}
      className="group relative z-10 w-px shrink-0 select-none bg-border focus:outline-none"
    >
      <div
        className={`absolute inset-y-0 -left-1 -right-1 cursor-col-resize transition-colors ${
          dragging
            ? "bg-cyan-400/75"
            : "group-hover:bg-cyan-400/45 group-focus-visible:bg-cyan-400/60"
        }`}
      />
    </div>
  );
}
