import { Maximize2, Minus, Plus } from "lucide-react";
import {
  type RefObject,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";

import { type CameraSnapshot, drawRuler, normalizeWheelDelta, wheelZoomFactor } from "@/lib/rulers";
import { prepare_gpu_surface, type VektaWasmEngine } from "@/wasm-pkg/vekta_wasm";

export type RendererPreference = "auto" | "gpu" | "cpu";
export type ActiveBackend = "initializing" | "gpu" | "cpu";

export interface EditorCanvasHandle {
  syncCamera: () => void;
}

interface EditorCanvasProps {
  engine: VektaWasmEngine;
  preference: RendererPreference;
  tool: "select" | "rectangle";
  pageWidth: number;
  pageHeight: number;
  spacePressed: boolean;
  canvasHandleRef: RefObject<EditorCanvasHandle | null>;
  onBackendChange: (backend: ActiveBackend, fallbackReason: string | null) => void;
  onToolSync: (tool: "select" | "rectangle") => void;
  onViewStateSync: () => void;
  onTransactionCommitted: () => void;
}

interface PointerDownPayload {
  selection_changed: boolean;
  cursor: string;
}

interface PointerUpPayload {
  committed: boolean;
  view_changed: boolean;
  camera_changed: boolean;
  active_tool: "select" | "rectangle";
}

export function EditorCanvas({
  engine,
  preference,
  tool,
  pageWidth,
  pageHeight,
  spacePressed,
  canvasHandleRef,
  onBackendChange,
  onToolSync,
  onViewStateSync,
  onTransactionCommitted,
}: EditorCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const topRulerRef = useRef<HTMLCanvasElement | null>(null);
  const leftRulerRef = useRef<HTMLCanvasElement | null>(null);

  const cursorCssRef = useRef<{ x: number; y: number } | null>(null);
  const pageDimsRef = useRef({ width: pageWidth, height: pageHeight });
  useEffect(() => {
    pageDimsRef.current = { width: pageWidth, height: pageHeight };
  }, [pageWidth, pageHeight]);

  const callbacksRef = useRef({
    onBackendChange,
    onToolSync,
    onViewStateSync,
    onTransactionCommitted,
  });
  useEffect(() => {
    callbacksRef.current = {
      onBackendChange,
      onToolSync,
      onViewStateSync,
      onTransactionCommitted,
    };
  }, [onBackendChange, onToolSync, onViewStateSync, onTransactionCommitted]);

  const [gpuFallbackFlavor, setGpuFallbackFlavor] = useState<{
    pref: RendererPreference;
    forcedCpu: boolean;
  }>({ pref: preference, forcedCpu: false });

  // Derive canvas flavor cleanly without cascading setState-in-effect.
  const canvasFlavor: "gpu" | "cpu" =
    preference === "cpu" || (gpuFallbackFlavor.pref === preference && gpuFallbackFlavor.forcedCpu)
      ? "cpu"
      : "gpu";

  const [cursorStyle, setCursorStyle] = useState<string>("default");
  const [zoomPercent, setZoomPercent] = useState<number>(100);
  const [cursorDoc, setCursorDoc] = useState<{ x: number; y: number } | null>(null);
  const hasFittedInitialPageRef = useRef(false);

  const redrawRulers = useCallback(() => {
    const cam = JSON.parse(engine.camera_state_json()) as CameraSnapshot;
    const cursor = cursorCssRef.current;
    const { width: pw, height: ph } = pageDimsRef.current;
    if (topRulerRef.current) {
      drawRuler(
        topRulerRef.current,
        "horizontal",
        cam.css_width,
        cam.pan_x,
        cam.zoom,
        pw,
        cursor?.x ?? null,
        cam.dpr,
      );
    }
    if (leftRulerRef.current) {
      drawRuler(
        leftRulerRef.current,
        "vertical",
        cam.css_height,
        cam.pan_y,
        cam.zoom,
        ph,
        cursor?.y ?? null,
        cam.dpr,
      );
    }
    return cam;
  }, [engine]);

  const syncCameraAndRulers = useCallback(() => {
    const cam = redrawRulers();
    const roundedZoom = Math.round(cam.zoom * 100);
    setZoomPercent((prev) => (prev === roundedZoom ? prev : roundedZoom));

    const cursor = cursorCssRef.current;
    if (cursor) {
      const nextDoc = {
        x: Math.round((cursor.x - cam.pan_x) / cam.zoom),
        y: Math.round((cursor.y - cam.pan_y) / cam.zoom),
      };
      setCursorDoc((prev) =>
        prev && prev.x === nextDoc.x && prev.y === nextDoc.y ? prev : nextDoc,
      );
    } else {
      setCursorDoc((prev) => (prev === null ? prev : null));
    }
  }, [redrawRulers]);

  useImperativeHandle(
    canvasHandleRef,
    () => ({
      syncCamera: syncCameraAndRulers,
    }),
    [syncCameraAndRulers],
  );

  useEffect(() => {
    engine.set_space_pan(spacePressed);
  }, [engine, spacePressed]);

  useEffect(() => {
    redrawRulers();
  }, [redrawRulers, pageWidth, pageHeight]);

  useEffect(() => {
    let cancelled = false;
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!canvas || !container) return;

    const dpr = window.devicePixelRatio || 1;
    const rect = container.getBoundingClientRect();
    const cssW = Math.max(1, rect.width);
    const cssH = Math.max(1, rect.height);
    canvas.width = Math.max(1, Math.round(cssW * dpr));
    canvas.height = Math.max(1, Math.round(cssH * dpr));

    async function attach() {
      if (!canvas) return;
      if (canvasFlavor === "gpu") {
        try {
          const prepared = await prepare_gpu_surface(canvas);
          if (cancelled) {
            prepared.free();
            return;
          }
          engine.attach_prepared_gpu(prepared);
          const curRect = containerRef.current?.getBoundingClientRect();
          const curW = Math.max(1, curRect?.width ?? cssW);
          const curH = Math.max(1, curRect?.height ?? cssH);
          const curDpr = window.devicePixelRatio || 1;
          if (!hasFittedInitialPageRef.current) {
            engine.resize(curW, curH, curDpr);
            engine.fit_page(curW, curH);
            hasFittedInitialPageRef.current = true;
          } else {
            engine.resize(curW, curH, curDpr);
          }
          syncCameraAndRulers();
          callbacksRef.current.onBackendChange("gpu", null);
        } catch (err) {
          if (cancelled) return;
          const reason = err instanceof Error ? err.message : String(err);
          callbacksRef.current.onBackendChange("cpu", reason);
          setGpuFallbackFlavor({ pref: preference, forcedCpu: true });
        }
      } else {
        try {
          engine.attach_cpu_canvas(canvas);
          if (cancelled) return;
          if (!hasFittedInitialPageRef.current) {
            engine.resize(cssW, cssH, dpr);
            engine.fit_page(cssW, cssH);
            hasFittedInitialPageRef.current = true;
          } else {
            engine.resize(cssW, cssH, dpr);
          }
          syncCameraAndRulers();
          callbacksRef.current.onBackendChange(
            "cpu",
            preference === "cpu" ? "Forced CPU fallback" : null,
          );
        } catch (err) {
          if (cancelled) return;
          console.error("Failed attaching CPU fallback canvas:", err);
        }
      }
    }

    void attach();

    return () => {
      cancelled = true;
      engine.detach_backend();
    };
  }, [canvasFlavor, engine, preference, syncCameraAndRulers]);

  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;

    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const dpr = window.devicePixelRatio || 1;
      const cssW = Math.max(1, entry.contentRect.width);
      const cssH = Math.max(1, entry.contentRect.height);
      canvas.width = Math.max(1, Math.round(cssW * dpr));
      canvas.height = Math.max(1, Math.round(cssH * dpr));
      try {
        engine.resize(cssW, cssH, dpr);
        syncCameraAndRulers();
      } catch (err) {
        console.error("Canvas resize render error:", err);
      }
    });

    observer.observe(container);
    return () => observer.disconnect();
  }, [engine, canvasFlavor, syncCameraAndRulers]);

  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;

    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = canvas.getBoundingClientRect();
      const x = e.clientX - rect.left;
      const y = e.clientY - rect.top;
      cursorCssRef.current = { x, y };

      const { dx, dy } = normalizeWheelDelta(e, rect.height);
      if (e.ctrlKey || e.metaKey) {
        if (dy !== 0) {
          engine.zoom_at(x, y, wheelZoomFactor(dy));
        }
      } else if (e.shiftKey && Math.abs(dx) < 1e-6) {
        engine.pan_by(-dy, 0);
      } else {
        engine.pan_by(-dx, -dy);
      }
      syncCameraAndRulers();
    };

    container.addEventListener("wheel", onWheel, { passive: false });
    return () => container.removeEventListener("wheel", onWheel);
  }, [engine, canvasFlavor, syncCameraAndRulers]);

  const getLocalCoords = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return {
      x: e.clientX - rect.left,
      y: e.clientY - rect.top,
    };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0 && e.button !== 1) return;
    if (e.button === 1) {
      // Suppress Chromium/WebView2 middle-click autoscroll indicator.
      e.preventDefault();
    }
    e.currentTarget.focus({ preventScroll: true });
    e.currentTarget.setPointerCapture(e.pointerId);
    const { x, y } = getLocalCoords(e);
    cursorCssRef.current = { x, y };
    engine.set_space_pan(spacePressed);
    const raw = engine.pointer_down(x, y, e.button);
    const res = JSON.parse(raw) as PointerDownPayload;
    setCursorStyle(res.cursor);
    syncCameraAndRulers();
    if (res.selection_changed) {
      callbacksRef.current.onViewStateSync();
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    // Runs directly in WASM with zero Tauri IPC calls during pointer moves/drags.
    const { x, y } = getLocalCoords(e);
    cursorCssRef.current = { x, y };
    engine.pointer_move(x, y);
    syncCameraAndRulers();
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    const { x, y } = getLocalCoords(e);
    cursorCssRef.current = { x, y };
    const raw = engine.pointer_up(x, y);
    const res = JSON.parse(raw) as PointerUpPayload;
    callbacksRef.current.onToolSync(res.active_tool);
    setCursorStyle(res.active_tool === "rectangle" ? "crosshair" : "default");
    syncCameraAndRulers();
    if (res.view_changed) {
      callbacksRef.current.onViewStateSync();
    }
    if (res.committed) {
      callbacksRef.current.onTransactionCommitted();
    }
  };

  const handlePointerCancel = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    engine.cancel_gesture();
    setCursorStyle(tool === "rectangle" ? "crosshair" : "default");
    syncCameraAndRulers();
  };

  const handlePointerLeave = () => {
    cursorCssRef.current = null;
    syncCameraAndRulers();
  };

  const activeCursor =
    cursorStyle === "grabbing"
      ? "grabbing"
      : spacePressed
        ? "grab"
        : tool === "rectangle" && cursorStyle === "default"
          ? "crosshair"
          : cursorStyle;

  return (
    <div className="grid h-full w-full grid-cols-[20px_1fr] grid-rows-[20px_1fr] bg-zinc-950">
      {/* Top-Left Ruler Origin Corner */}
      <div className="flex items-center justify-center border-r border-b border-border bg-[#111114] text-[8px] font-mono text-zinc-500">
        px
      </div>

      {/* Horizontal Ruler */}
      <canvas ref={topRulerRef} className="block h-5 w-full select-none pointer-events-none" />

      {/* Vertical Ruler */}
      <canvas ref={leftRulerRef} className="block h-full w-5 select-none pointer-events-none" />

      {/* Interactive WASM Canvas Viewport */}
      <div ref={containerRef} className="relative h-full w-full min-w-0 min-h-0 overflow-hidden">
        <canvas
          key={canvasFlavor}
          ref={canvasRef}
          tabIndex={-1}
          className="block h-full w-full touch-none outline-none"
          style={{ cursor: activeCursor }}
          onMouseDown={(e) => {
            if (e.button === 1) e.preventDefault();
          }}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerCancel}
          onPointerLeave={handlePointerLeave}
        />

        {/* Ruler Coordinate Readout & Zoom Controls */}
        <div
          className="pointer-events-auto absolute bottom-3 right-3 flex items-center gap-1 rounded-md border border-border bg-card/90 px-1.5 py-1 text-[11px] text-zinc-300 shadow-lg backdrop-blur-sm"
          onPointerDown={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
        >
          {cursorDoc && (
            <>
              <span className="px-1.5 font-mono text-[10px] tabular-nums text-zinc-400">
                X {cursorDoc.x} Y {cursorDoc.y}
              </span>
              <div className="h-3.5 w-px bg-border" />
            </>
          )}
          <button
            type="button"
            onClick={() => {
              engine.zoom_step(-1);
              syncCameraAndRulers();
            }}
            aria-label="Zoom out"
            title="Zoom out (Ctrl+-)"
            className="flex h-5 w-5 items-center justify-center rounded text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 cursor-pointer"
          >
            <Minus className="size-3" />
          </button>
          <button
            type="button"
            onClick={() => {
              engine.zoom_100();
              syncCameraAndRulers();
            }}
            title="Zoom to 100% (Ctrl+1)"
            className="min-w-[42px] rounded px-1 py-0.5 text-center font-mono text-[11px] tabular-nums hover:bg-zinc-800 hover:text-zinc-100 cursor-pointer"
          >
            {zoomPercent}%
          </button>
          <button
            type="button"
            onClick={() => {
              engine.zoom_step(1);
              syncCameraAndRulers();
            }}
            aria-label="Zoom in"
            title="Zoom in (Ctrl+=)"
            className="flex h-5 w-5 items-center justify-center rounded text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 cursor-pointer"
          >
            <Plus className="size-3" />
          </button>
          <div className="h-3.5 w-px bg-border" />
          <button
            type="button"
            onClick={() => {
              engine.fit_active_page();
              syncCameraAndRulers();
            }}
            aria-label="Fit page"
            title="Fit page (Ctrl+0 / Shift+1)"
            className="flex h-5 items-center gap-1 rounded px-1.5 text-[11px] text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 cursor-pointer"
          >
            <Maximize2 className="size-3" />
            Fit
          </button>
        </div>
      </div>
    </div>
  );
}
