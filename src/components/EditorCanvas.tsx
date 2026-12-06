import { useEffect, useRef, useState } from "react";

import { prepare_gpu_surface, type VektaWasmEngine } from "@/wasm-pkg/vekta_wasm";

export type RendererPreference = "auto" | "gpu" | "cpu";
export type ActiveBackend = "initializing" | "gpu" | "cpu";

interface EditorCanvasProps {
  engine: VektaWasmEngine;
  preference: RendererPreference;
  tool: "select" | "rectangle";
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
  active_tool: "select" | "rectangle";
}

export function EditorCanvas({
  engine,
  preference,
  tool,
  onBackendChange,
  onToolSync,
  onViewStateSync,
  onTransactionCommitted,
}: EditorCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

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
  const hasFittedInitialPageRef = useRef(false);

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
            engine.fit_page(curW, curH);
            hasFittedInitialPageRef.current = true;
          } else {
            engine.resize(curW, curH, curDpr);
          }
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
            engine.fit_page(cssW, cssH);
            hasFittedInitialPageRef.current = true;
          } else {
            engine.resize(cssW, cssH, dpr);
          }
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
  }, [canvasFlavor, engine, preference]);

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
      } catch (err) {
        console.error("Canvas resize render error:", err);
      }
    });

    observer.observe(container);
    return () => observer.disconnect();
  }, [engine, canvasFlavor]);

  const getLocalCoords = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return {
      x: e.clientX - rect.left,
      y: e.clientY - rect.top,
    };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const { x, y } = getLocalCoords(e);
    const raw = engine.pointer_down(x, y, e.button);
    const res = JSON.parse(raw) as PointerDownPayload;
    setCursorStyle(res.cursor);
    if (res.selection_changed) {
      callbacksRef.current.onViewStateSync();
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    // Runs directly in WASM with zero Tauri IPC calls during pointer moves/drags.
    const { x, y } = getLocalCoords(e);
    engine.pointer_move(x, y);
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    const { x, y } = getLocalCoords(e);
    const raw = engine.pointer_up(x, y);
    const res = JSON.parse(raw) as PointerUpPayload;
    callbacksRef.current.onToolSync(res.active_tool);
    setCursorStyle(res.active_tool === "rectangle" ? "crosshair" : "default");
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
  };

  const activeCursor =
    tool === "rectangle" && cursorStyle === "default" ? "crosshair" : cursorStyle;

  return (
    <div ref={containerRef} className="relative h-full w-full overflow-hidden bg-zinc-950">
      <canvas
        key={canvasFlavor}
        ref={canvasRef}
        className="block h-full w-full touch-none outline-none"
        style={{ cursor: activeCursor }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerCancel}
      />
    </div>
  );
}
