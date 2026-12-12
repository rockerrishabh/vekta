import { Eye, EyeOff, Maximize2, Minus, Plus } from "lucide-react";
import {
  type RefObject,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";

import { type CanvasCursorState, resolveCanvasCssCursor } from "@/lib/cursors";
import { type CameraSnapshot, drawRuler, normalizeWheelDelta, wheelZoomFactor } from "@/lib/rulers";
import { prepare_gpu_surface, type VektaWasmEngine } from "@/wasm-pkg/vekta_wasm";

export type RendererPreference = "auto" | "gpu" | "cpu";
export type ActiveBackend = "initializing" | "gpu" | "cpu";

export interface EditorCanvasHandle {
  syncCamera: () => void;
}

export type CanvasTool = "select" | "hand" | "rectangle" | "frame";

interface EditorCanvasProps {
  engine: VektaWasmEngine;
  preference: RendererPreference;
  tool: CanvasTool;
  pageWidth: number;
  pageHeight: number;
  guidesVisible: boolean;
  spacePressed: boolean;
  canvasHandleRef: RefObject<EditorCanvasHandle | null>;
  gpuRecoverySignal: number;
  gpuManualRetrySignal: number;
  onBackendChange: (backend: ActiveBackend, fallbackReason: string | null) => void;
  onToolSync: (tool: CanvasTool) => void;
  onToggleGuides: () => void;
  onViewStateSync: () => void;
  onTransactionCommitted: (operationError?: string) => void;
  onZoomChange?: (percent: number) => void;
}

interface PointerDownPayload {
  selection_changed: boolean;
  cursor: string;
}

interface PointerUpPayload {
  committed: boolean;
  view_changed: boolean;
  camera_changed: boolean;
  active_tool: CanvasTool;
}

export function EditorCanvas({
  engine,
  preference,
  tool,
  pageWidth,
  pageHeight,
  guidesVisible,
  spacePressed,
  canvasHandleRef,
  gpuRecoverySignal,
  gpuManualRetrySignal,
  onBackendChange,
  onToolSync,
  onToggleGuides,
  onViewStateSync,
  onTransactionCommitted,
  onZoomChange,
}: EditorCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const topRulerRef = useRef<HTMLCanvasElement | null>(null);
  const leftRulerRef = useRef<HTMLCanvasElement | null>(null);

  const cursorCssRef = useRef<{ x: number; y: number } | null>(null);
  const activeGestureRef = useRef(false);
  const activePointerIdRef = useRef<number | null>(null);
  const pageDimsRef = useRef({ width: pageWidth, height: pageHeight });
  useEffect(() => {
    pageDimsRef.current = { width: pageWidth, height: pageHeight };
  }, [pageWidth, pageHeight]);

  const callbacksRef = useRef({
    onBackendChange,
    onToolSync,
    onViewStateSync,
    onTransactionCommitted,
    onZoomChange,
  });
  useEffect(() => {
    callbacksRef.current = {
      onBackendChange,
      onToolSync,
      onViewStateSync,
      onTransactionCommitted,
      onZoomChange,
    };
  }, [onBackendChange, onToolSync, onViewStateSync, onTransactionCommitted, onZoomChange]);

  // Test-only observability hook: exposes the engine on window only
  // when the frontend was built with VITE_ENABLE_TEST_HOOKS=1 (native
  // qualification builds). Production artifacts never set it.
  useEffect(() => {
    if (import.meta.env.VITE_ENABLE_TEST_HOOKS !== "1") return;
    const w = window as unknown as Record<string, unknown>;
    w.__vektaEngine = engine;
    return () => {
      if (w.__vektaEngine === engine) delete w.__vektaEngine;
    };
  }, [engine]);

  const [gpuFallbackFlavor, setGpuFallbackFlavor] = useState<{
    pref: RendererPreference;
    forcedCpu: boolean;
    reason: string | null;
    manualRetrySignal: number;
  }>({ pref: preference, forcedCpu: false, reason: null, manualRetrySignal: gpuManualRetrySignal });
  const [gpuRecoveryNonce, setGpuRecoveryNonce] = useState(0);
  const gpuRecoveryAttemptedRef = useRef(false);
  const lastObservedDeviceLossRef = useRef<string | null>(null);
  const previousGpuRecoverySignalRef = useRef(gpuRecoverySignal);

  // Derive canvas flavor cleanly without cascading setState-in-effect.
  const canvasFlavor: "gpu" | "cpu" =
    preference === "cpu" ||
    (gpuFallbackFlavor.pref === preference &&
      gpuFallbackFlavor.manualRetrySignal === gpuManualRetrySignal &&
      gpuFallbackFlavor.forcedCpu)
      ? "cpu"
      : "gpu";

  const requestGpuRecovery = useCallback(
    (reason: string) => {
      if (canvasFlavor !== "gpu") return;
      if (gpuRecoveryAttemptedRef.current) {
        callbacksRef.current.onBackendChange("initializing", `GPU recovery failed: ${reason}`);
        setGpuFallbackFlavor({
          pref: preference,
          forcedCpu: true,
          reason: `GPU recovery failed: ${reason}`,
          manualRetrySignal: gpuManualRetrySignal,
        });
        return;
      }
      gpuRecoveryAttemptedRef.current = true;
      callbacksRef.current.onBackendChange("initializing", `Recovering GPU: ${reason}`);
      setGpuRecoveryNonce((attempt) => attempt + 1);
    },
    [canvasFlavor, gpuManualRetrySignal, preference],
  );

  const [cursorStyle, setCursorStyle] = useState<string>("default");
  const [zoomPercent, setZoomPercent] = useState<number>(100);
  const zoomPercentRef = useRef(100);
  // Top-level frame labels (DOM overlay, projected from cached rects).
  const frameRectsRef = useRef<
    { id: string; name: string; x: number; y: number }[]
  >([]);
  const frameLabelsRevRef = useRef(-1);
  const frameLabelsSigRef = useRef("");
  const [frameLabels, setFrameLabels] = useState<
    { id: string; name: string; left: number; top: number }[]
  >([]);
  const [cursorDoc, setCursorDoc] = useState<{ x: number; y: number } | null>(null);
  const hasFittedInitialPageRef = useRef(false);

  const refreshCanvasCursor = useCallback(() => {
    const pos = cursorCssRef.current;
    const rect = canvasRef.current?.getBoundingClientRect();
    const x = pos?.x ?? (rect ? rect.width * 0.5 : 0);
    const y = pos?.y ?? (rect ? rect.height * 0.5 : 0);
    try {
      const state = JSON.parse(engine.canvas_cursor_json(x, y)) as CanvasCursorState;
      const next = resolveCanvasCssCursor(state);
      setCursorStyle((prev) => (prev === next ? prev : next));
    } catch {
      // Fall back quietly if engine isn't initialized
    }
  }, [engine]);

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
    // Frame labels: refresh cached top-level frame rects only when the
    // document revision moved (cheap prefix scan; full parse is rare),
    // then project from cache on every camera sync.
    const rawView = engine.view_state_json();
    const revIndex = rawView.indexOf('"revision":');
    const rev =
      revIndex >= 0
        ? Number.parseInt(rawView.slice(revIndex + 11, revIndex + 27), 10)
        : -1;
    if (rev !== frameLabelsRevRef.current) {
      frameLabelsRevRef.current = rev;
      try {
        const view = JSON.parse(rawView) as {
          layers: {
            id: string;
            name: string;
            kind: string;
            depth: number;
            x: number;
            y: number;
          }[];
        };
        frameRectsRef.current = view.layers
          .filter((l) => l.kind === "frame" && l.depth === 0)
          .map((l) => ({ id: l.id, name: l.name, x: l.x, y: l.y }));
      } catch {
        frameRectsRef.current = [];
      }
    }
    const projected = frameRectsRef.current.map((f) => ({
      id: f.id,
      name: f.name,
      left: cam.pan_x + f.x * cam.zoom,
      top: cam.pan_y + f.y * cam.zoom,
    }));
    const sig = projected
      .map((p) => `${p.id}:${Math.round(p.left)},${Math.round(p.top)}`)
      .join("|");
    if (sig !== frameLabelsSigRef.current) {
      frameLabelsSigRef.current = sig;
      setFrameLabels(projected);
    }
    const roundedZoom = Math.round(cam.zoom * 100);
    if (zoomPercentRef.current !== roundedZoom) {
      zoomPercentRef.current = roundedZoom;
      setZoomPercent(roundedZoom);
      callbacksRef.current.onZoomChange?.(roundedZoom);
    }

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
  }, [engine, redrawRulers]);

  const cancelActiveGesture = useCallback(() => {
    if (!activeGestureRef.current) return;
    activeGestureRef.current = false;
    activePointerIdRef.current = null;
    try {
      engine.cancel_gesture();
    } catch (err) {
      callbacksRef.current.onTransactionCommitted(err instanceof Error ? err.message : String(err));
    }
    refreshCanvasCursor();
    syncCameraAndRulers();
  }, [engine, refreshCanvasCursor, syncCameraAndRulers]);

  useEffect(() => {
    window.addEventListener("blur", cancelActiveGesture);
    return () => window.removeEventListener("blur", cancelActiveGesture);
  }, [cancelActiveGesture]);

  useImperativeHandle(
    canvasHandleRef,
    () => ({
      syncCamera: () => {
        syncCameraAndRulers();
        refreshCanvasCursor();
      },
    }),
    [refreshCanvasCursor, syncCameraAndRulers],
  );

  useEffect(() => {
    engine.set_space_pan(spacePressed);
    refreshCanvasCursor();
  }, [engine, refreshCanvasCursor, spacePressed]);

  useEffect(() => {
    refreshCanvasCursor();
  }, [refreshCanvasCursor, tool]);

  useEffect(() => {
    // Fault-injection triggers (M02.5 gate 7) exist only in builds made
    // with VITE_FAULT_INJECTION=1 (CI UI-test staging); production builds
    // dead-code-eliminate them entirely (S16). The WASM method itself is
    // additionally feature-gated inside the engine.
    if (!import.meta.env.VITE_FAULT_INJECTION) return;
    const onFaultInjectionKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey && e.altKey && e.shiftKey) || e.code !== "KeyL") return;
      const inject = (engine as unknown as { force_device_loss?: () => boolean }).force_device_loss;
      if (typeof inject === "function" && inject.call(engine)) {
        e.preventDefault();
      }
    };
    // Capture phase: app shortcut handlers stop propagation in the bubble
    // phase, which would otherwise swallow this chord before it reaches
    // a window bubble listener.
    window.addEventListener("keydown", onFaultInjectionKey, true);
    return () => window.removeEventListener("keydown", onFaultInjectionKey, true);
  }, [engine]);

  // Fault-injection via URL param (?inject-device-loss=1): deterministic
  // trigger for shells where synthetic keyboard chords are unreliable.
  // Fires twice, spaced past the 500ms loss poll + reattach, so the second
  // loss exhausts bounded recovery and lands on the CPU fallback.
  useEffect(() => {
    if (!import.meta.env.VITE_FAULT_INJECTION) return;
    const params = new URLSearchParams(window.location.search);
    if (params.get("inject-device-loss") !== "1") return;
    const inject = (engine as unknown as { force_device_loss?: () => boolean }).force_device_loss;
    if (typeof inject !== "function") return;
    let cancelled = false;
    const timers = [8000, 14000].map((ms) =>
      window.setTimeout(() => {
        if (!cancelled) inject.call(engine);
      }, ms),
    );
    return () => {
      cancelled = true;
      timers.forEach((t) => window.clearTimeout(t));
    };
  }, [engine]);

  useEffect(() => {
    const onModifierChange = (e: KeyboardEvent) => {
      if (
        e.key === "Shift" ||
        e.key === "Control" ||
        e.key === "Meta" ||
        e.key === "Alt" ||
        e.code === "Space"
      ) {
        refreshCanvasCursor();
      }
    };
    const onBlur = () => refreshCanvasCursor();
    window.addEventListener("keydown", onModifierChange);
    window.addEventListener("keyup", onModifierChange);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onModifierChange);
      window.removeEventListener("keyup", onModifierChange);
      window.removeEventListener("blur", onBlur);
    };
  }, [refreshCanvasCursor]);

  useEffect(() => {
    redrawRulers();
  }, [redrawRulers, pageWidth, pageHeight]);

  useEffect(() => {
    if (previousGpuRecoverySignalRef.current === gpuRecoverySignal) return;
    previousGpuRecoverySignalRef.current = gpuRecoverySignal;
    requestGpuRecovery(`render failed (${gpuRecoverySignal})`);
  }, [gpuRecoverySignal, requestGpuRecovery]);

  useEffect(() => {
    gpuRecoveryAttemptedRef.current = false;
    lastObservedDeviceLossRef.current = null;
  }, [gpuManualRetrySignal, preference]);

  useEffect(() => {
    if (canvasFlavor !== "gpu") {
      lastObservedDeviceLossRef.current = null;
      return;
    }
    // Event-driven loss notification from the engine's device-lost
    // callback (dispatched on a browser task, never while the engine
    // is mutably borrowed). This listener only reads current-backend
    // state and schedules recovery through React state — it never
    // mutates the engine synchronously during dispatch, so there is
    // no reentrant WASM borrowing. Stale events from retired devices
    // resolve to no current reason and are ignored (generation
    // fencing by backend identity); requestGpuRecovery's bounded
    // attempt guard deduplicates against render-path detection.
    const onDeviceLost = () => {
      let reason: string | null;
      try {
        reason = engine.gpu_device_lost_reason() ?? null;
      } catch (err) {
        requestGpuRecovery(err instanceof Error ? err.message : String(err));
        return;
      }
      if (!reason) return;
      if (lastObservedDeviceLossRef.current !== reason) {
        lastObservedDeviceLossRef.current = reason;
        requestGpuRecovery(`device lost: ${reason}`);
      }
    };
    window.addEventListener("vekta:gpu-device-lost", onDeviceLost);
    return () => window.removeEventListener("vekta:gpu-device-lost", onDeviceLost);
  }, [canvasFlavor, engine, requestGpuRecovery]);

  useEffect(() => {
    let cancelled = false;
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!canvas || !container) return;

    const dpr = Math.min(4, Math.max(1, window.devicePixelRatio || 1));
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
          const curDpr = Math.min(4, Math.max(1, window.devicePixelRatio || 1));
          if (!hasFittedInitialPageRef.current) {
            engine.resize(curW, curH, curDpr);
            engine.fit_page(curW, curH);
            hasFittedInitialPageRef.current = true;
          } else {
            engine.resize(curW, curH, curDpr);
          }
          syncCameraAndRulers();
          refreshCanvasCursor();
          // A fresh device starts with no loss; clear the poll dedupe so a
          // later loss with an identical reason string is not mistaken for
          // the already-handled one.
          lastObservedDeviceLossRef.current = null;
          callbacksRef.current.onBackendChange("gpu", null);
        } catch (err) {
          if (cancelled) return;
          const reason = err instanceof Error ? err.message : String(err);
          callbacksRef.current.onBackendChange("cpu", reason);
          setGpuFallbackFlavor({
            pref: preference,
            forcedCpu: true,
            reason,
            manualRetrySignal: gpuManualRetrySignal,
          });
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
          refreshCanvasCursor();
          callbacksRef.current.onBackendChange(
            "cpu",
            (gpuFallbackFlavor.pref === preference &&
            gpuFallbackFlavor.forcedCpu &&
            gpuFallbackFlavor.manualRetrySignal === gpuManualRetrySignal
              ? gpuFallbackFlavor.reason
              : null) ?? (preference === "cpu" ? "Forced CPU fallback" : null),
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
  }, [
    canvasFlavor,
    engine,
    gpuRecoveryNonce,
    gpuManualRetrySignal,
    gpuFallbackFlavor.reason,
    gpuFallbackFlavor.pref,
    gpuFallbackFlavor.forcedCpu,
    gpuFallbackFlavor.manualRetrySignal,
    preference,
    refreshCanvasCursor,
    syncCameraAndRulers,
  ]);

  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;

    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const dpr = Math.min(4, Math.max(1, window.devicePixelRatio || 1));
      const cssW = Math.max(1, entry.contentRect.width);
      const cssH = Math.max(1, entry.contentRect.height);
      canvas.width = Math.max(1, Math.round(cssW * dpr));
      canvas.height = Math.max(1, Math.round(cssH * dpr));
      try {
        engine.resize(cssW, cssH, dpr);
        syncCameraAndRulers();
      } catch (err) {
        console.error("Canvas resize render error:", err);
        const reason = err instanceof Error ? err.message : String(err);
        if (reason.includes("GPU_RECOVERY_REQUIRED:")) requestGpuRecovery(reason);
      }
    });

    observer.observe(container);
    return () => observer.disconnect();
  }, [engine, canvasFlavor, requestGpuRecovery, syncCameraAndRulers]);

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
      refreshCanvasCursor();
    };

    container.addEventListener("wheel", onWheel, { passive: false });
    return () => container.removeEventListener("wheel", onWheel);
  }, [engine, canvasFlavor, refreshCanvasCursor, syncCameraAndRulers]);

  const getCanvasCoordsFromClient = (clientX: number, clientY: number) => {
    const rect = canvasRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return {
      x: clientX - rect.left,
      y: clientY - rect.top,
    };
  };

  const getLocalCoords = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return {
      x: e.clientX - rect.left,
      y: e.clientY - rect.top,
    };
  };

  const handleRulerPointerDown = (
    axis: "horizontal" | "vertical",
    e: React.PointerEvent<HTMLCanvasElement>,
  ) => {
    if (e.button !== 0) return;
    if (activePointerIdRef.current !== null) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    activePointerIdRef.current = e.pointerId;
    const { x, y } = getCanvasCoordsFromClient(e.clientX, e.clientY);
    activeGestureRef.current = true;
    try {
      engine.start_ruler_guide(axis, x, y);
    } catch (err) {
      cancelActiveGesture();
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      callbacksRef.current.onTransactionCommitted(err instanceof Error ? err.message : String(err));
    }
  };

  const handleRulerPointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!activeGestureRef.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const { x, y } = getCanvasCoordsFromClient(e.clientX, e.clientY);
    cursorCssRef.current = { x, y };
    engine.move_ruler_guide(x, y);
    syncCameraAndRulers();
  };

  const handleRulerPointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!activeGestureRef.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    activeGestureRef.current = false;
    activePointerIdRef.current = null;
    e.currentTarget.releasePointerCapture(e.pointerId);
    const { x, y } = getCanvasCoordsFromClient(e.clientX, e.clientY);
    let committed: boolean;
    try {
      committed = engine.finish_ruler_guide(x, y);
    } catch (err) {
      try {
        engine.cancel_gesture();
      } catch (cancelError) {
        callbacksRef.current.onTransactionCommitted(
          cancelError instanceof Error ? cancelError.message : String(cancelError),
        );
      }
      callbacksRef.current.onTransactionCommitted(err instanceof Error ? err.message : String(err));
      syncCameraAndRulers();
      return;
    }
    syncCameraAndRulers();
    if (committed) {
      callbacksRef.current.onViewStateSync();
      callbacksRef.current.onTransactionCommitted();
    }
  };

  const handleRulerPointerCancel = (e: React.PointerEvent<HTMLCanvasElement>) => {
    cancelActiveGesture();
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0 && e.button !== 1) return;
    // Multi-pointer safety: a second pointer must not overwrite the
    // in-flight gesture state (3.4).
    if (activePointerIdRef.current !== null) return;
    if (e.button === 1) {
      // Suppress Chromium/WebView2 middle-click autoscroll indicator.
      e.preventDefault();
    }
    e.currentTarget.focus({ preventScroll: true });
    e.currentTarget.setPointerCapture(e.pointerId);
    activePointerIdRef.current = e.pointerId;
    const { x, y } = getLocalCoords(e);
    cursorCssRef.current = { x, y };
    engine.set_space_pan(spacePressed);
    activeGestureRef.current = true;
    let res: PointerDownPayload;
    try {
      const raw = engine.pointer_down_ex(
        x,
        y,
        e.button,
        e.shiftKey,
        e.ctrlKey || e.metaKey,
        e.altKey,
        Math.max(1, e.detail),
      );
      res = JSON.parse(raw) as PointerDownPayload;
    } catch (err) {
      cancelActiveGesture();
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      callbacksRef.current.onTransactionCommitted(err instanceof Error ? err.message : String(err));
      return;
    }
    refreshCanvasCursor();
    syncCameraAndRulers();
    if (res.selection_changed) {
      callbacksRef.current.onViewStateSync();
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (activeGestureRef.current && e.pointerId !== activePointerIdRef.current) return;
    // Runs directly in WASM with zero Tauri IPC calls during pointer moves/drags.
    const { x, y } = getLocalCoords(e);
    cursorCssRef.current = { x, y };
    engine.pointer_move_ex(x, y, e.shiftKey, e.ctrlKey || e.metaKey, e.altKey);
    refreshCanvasCursor();
    syncCameraAndRulers();
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!activeGestureRef.current) return;
    if (e.pointerId !== activePointerIdRef.current) return;
    activeGestureRef.current = false;
    activePointerIdRef.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    const { x, y } = getLocalCoords(e);
    cursorCssRef.current = { x, y };
    let raw: string;
    try {
      raw = engine.pointer_up_ex(x, y, e.shiftKey, e.ctrlKey || e.metaKey, e.altKey);
    } catch (err) {
      callbacksRef.current.onTransactionCommitted(err instanceof Error ? err.message : String(err));
      refreshCanvasCursor();
      syncCameraAndRulers();
      return;
    }
    const res = JSON.parse(raw) as PointerUpPayload;
    callbacksRef.current.onToolSync(res.active_tool);
    refreshCanvasCursor();
    syncCameraAndRulers();
    if (res.view_changed) {
      callbacksRef.current.onViewStateSync();
    }
    if (res.committed) {
      callbacksRef.current.onTransactionCommitted();
    }
  };

  const handlePointerCancel = (e: React.PointerEvent<HTMLCanvasElement>) => {
    cancelActiveGesture();
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
  };

  const handlePointerLeave = () => {
    cursorCssRef.current = null;
    syncCameraAndRulers();
  };

  return (
    <div className="grid h-full w-full grid-cols-[20px_1fr] grid-rows-[20px_1fr] bg-background">
      {/* Top-Left Ruler Origin Corner */}
      <div className="flex items-center justify-center border-r border-b border-border bg-card text-[8px] font-mono text-muted-foreground">
        px
      </div>

      {/* Horizontal Ruler (drag down to create Horizontal guide) */}
      <canvas
        ref={topRulerRef}
        title="Drag down to create a horizontal guide"
        onPointerDown={(e) => handleRulerPointerDown("horizontal", e)}
        onPointerMove={handleRulerPointerMove}
        onPointerUp={handleRulerPointerUp}
        onPointerCancel={handleRulerPointerCancel}
        onLostPointerCapture={cancelActiveGesture}
        className="block h-5 w-full select-none cursor-ns-resize touch-none"
      />

      {/* Vertical Ruler (drag right to create Vertical guide) */}
      <canvas
        ref={leftRulerRef}
        title="Drag right to create a vertical guide"
        onPointerDown={(e) => handleRulerPointerDown("vertical", e)}
        onPointerMove={handleRulerPointerMove}
        onPointerUp={handleRulerPointerUp}
        onPointerCancel={handleRulerPointerCancel}
        onLostPointerCapture={cancelActiveGesture}
        className="block h-full w-5 select-none cursor-ew-resize touch-none"
      />

      {/* Interactive WASM Canvas Viewport */}
      <div ref={containerRef} className="relative h-full w-full min-w-0 min-h-0 overflow-hidden">
        <canvas
          key={canvasFlavor}
          ref={canvasRef}
          aria-label="Editor canvas"
          tabIndex={-1}
          className="block h-full w-full touch-none outline-none"
          style={{ cursor: cursorStyle }}
          onMouseDown={(e) => {
            if (e.button === 1) e.preventDefault();
          }}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerCancel}
          onLostPointerCapture={cancelActiveGesture}
          onPointerLeave={handlePointerLeave}
        />

        {/* Frame name labels (DOM overlay projected from cached rects) */}
        {frameLabels.map((label) => (
          <div
            key={label.id}
            data-frame-label={label.name}
            className="pointer-events-none absolute z-10 whitespace-nowrap rounded-sm bg-card/80 px-1 py-px text-[10px] leading-tight text-muted-foreground"
            style={{
              left: label.left,
              top: label.top,
              transform: "translateY(-115%)",
            }}
          >
            {label.name}
          </div>
        ))}

        {/* Ruler Coordinate Readout & Zoom Controls */}
        <div
          className="pointer-events-auto absolute bottom-3 right-3 flex items-center gap-1 rounded-md border border-border bg-card/90 px-1.5 py-1 text-[11px] text-muted-foreground shadow-lg backdrop-blur-sm"
          onPointerDown={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
        >
          {cursorDoc && (
            <>
              <span className="px-1.5 font-mono text-[10px] tabular-nums text-muted-foreground">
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
            className="flex h-5 w-5 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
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
            className="min-w-10.5 rounded px-1 py-0.5 text-center font-mono text-[11px] tabular-nums hover:bg-accent hover:text-foreground cursor-pointer"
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
            className="flex h-5 w-5 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
          >
            <Plus className="size-3" />
          </button>
          <div className="h-3.5 w-px bg-border" />
          <button
            type="button"
            onClick={onToggleGuides}
            aria-label={guidesVisible ? "Hide guides" : "Show guides"}
            title={guidesVisible ? "Hide guides (Ctrl+;)" : "Show guides (Ctrl+;)"}
            className={`flex h-5 items-center gap-1 rounded px-1.5 text-[11px] cursor-pointer ${
              guidesVisible
                ? "text-primary hover:bg-accent hover:text-primary"
                : "text-muted-foreground hover:bg-accent hover:text-foreground"
            }`}
          >
            {guidesVisible ? <Eye className="size-3" /> : <EyeOff className="size-3" />}
            Guides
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
            className="flex h-5 items-center gap-1 rounded px-1.5 text-[11px] text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
          >
            <Maximize2 className="size-3" />
            Fit
          </button>
        </div>
      </div>
    </div>
  );
}
