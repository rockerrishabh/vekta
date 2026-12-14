import {
  AlignCenterHorizontal,
  AlignCenterVertical,
  AlignEndHorizontal,
  AlignEndVertical,
  AlignHorizontalSpaceBetween,
  AlignStartHorizontal,
  AlignStartVertical,
  AlignVerticalSpaceBetween,
  ChevronRight,
  Group,
  Lock,
  Trash2,
  Ungroup,
} from "lucide-react";
import { type RefObject, useCallback, useEffect, useRef, useState } from "react";

import type { CanvasTool } from "@/components/EditorCanvas";
import { FramePresetBrowser, FramePresetSelect } from "@/components/FramePresetBrowser";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { RgbaColor } from "@/generated/editor-command";
import type { EditorViewState } from "@/generated/editor-view";
import { DEFAULT_FILL } from "@/lib/appearance";
import { CURATED_SWATCHES, hexToRgba, rgbaToHex, rgbaToHexOpaque, sameRgba } from "@/lib/color";

export interface InspectorTransformPatch {
  x?: number;
  y?: number;
  width?: number;
  height?: number;
  rotationDeg?: number;
}

interface InspectorPanelProps {
  view: EditorViewState;
  width?: number;
  commitPendingRef: RefObject<(() => void) | null>;
  onTransformNode: (nodeId: string, patch: InspectorTransformPatch) => void;
  onPreviewTransformNode: (nodeId: string, patch: InspectorTransformPatch) => void;
  onSetFill: (nodeIds: string[], fill: RgbaColor) => void;
  onPreviewSetFill: (nodeIds: string[], fill: RgbaColor) => void;
  onClearFill: (nodeIds: string[]) => void;
  onPreviewClearFill: (nodeIds: string[]) => void;
  onSetFrameClip: (nodeId: string, clipContent: boolean) => void;
  onRenameNode: (nodeId: string, name: string) => void;
  onResizePage: (pageId: string, width: number, height: number) => void;
  onPreviewResizePage: (pageId: string, width: number, height: number) => void;
  onClearPreview: () => void;
  onDeleteNodes: (nodeIds: string[]) => void;
  onDeleteGuide: (pageId: string, guideId: string) => void;
  onToggleGuides: () => void;
  onAlign: (option: string) => void;
  onDistribute: (axis: string) => void;
  onGroup: () => void;
  onUngroup: () => void;
  onCollapse: () => void;
  tool: CanvasTool;
  onCreateFramePreset: (width: number, height: number, name?: string) => void;
}

function formatNum(value: number): string {
  if (!Number.isFinite(value)) return "0";
  return String(Math.round(value * 10000) / 10000);
}

function alphaToPercentString(alpha: number): string {
  return String(Math.round((Math.max(0, Math.min(255, alpha)) / 255) * 100));
}

export function InspectorPanel({
  view,
  width = 256,
  commitPendingRef,
  onTransformNode,
  onPreviewTransformNode,
  onSetFill,
  onPreviewSetFill,
  onClearFill,
  onPreviewClearFill,
  onSetFrameClip,
  onRenameNode,
  onResizePage,
  onPreviewResizePage,
  onClearPreview,
  onDeleteNodes,
  onDeleteGuide,
  onToggleGuides,
  onAlign,
  onDistribute,
  onGroup,
  onUngroup,
  onCollapse,
  tool,
  onCreateFramePreset,
}: InspectorPanelProps) {
  const selectedNode = view.selected_node ?? null;

  useEffect(() => {
    if (view.selection.length >= 2 || (!selectedNode && view.selection.length === 0)) {
      // Non-single-node modes commit inline via their own component ref cleanup
    }
  }, [selectedNode, view.selection.length]);

  return (
    <aside data-panel="inspector" style={{ width }} className="flex shrink-0 flex-col bg-card">
      <div className="flex h-8 shrink-0 items-center justify-between border-b border-border px-2 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
        Inspector
        <button
          type="button"
          aria-label="Collapse Inspector panel"
          title="Collapse Inspector panel"
          onClick={onCollapse}
          className="rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
        >
          <ChevronRight aria-hidden="true" className="size-3.5" />
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        {view.selection.length >= 2 ? (
          <MultiSelectInspector
            view={view}
            commitPendingRef={commitPendingRef}
            onSetFill={onSetFill}
            onPreviewSetFill={onPreviewSetFill}
            onClearFill={onClearFill}
            onPreviewClearFill={onPreviewClearFill}
            onClearPreview={onClearPreview}
            onDeleteNodes={onDeleteNodes}
            onAlign={onAlign}
            onDistribute={onDistribute}
            onGroup={onGroup}
          />
        ) : selectedNode ? (
          <NodeInspector
            key={selectedNode.id}
            node={selectedNode}
            commitPendingRef={commitPendingRef}
            onTransformChange={(patch) => onTransformNode(selectedNode.id, patch)}
            onPreviewTransformChange={(patch) => onPreviewTransformNode(selectedNode.id, patch)}
            onFillChange={(rgba) => onSetFill([selectedNode.id], rgba)}
            onPreviewFillChange={(rgba) => onPreviewSetFill([selectedNode.id], rgba)}
            onClearFill={() => onClearFill([selectedNode.id])}
            onPreviewClearFill={() => onPreviewClearFill([selectedNode.id])}
            onClearPreview={onClearPreview}
            onClipChange={(clip) => onSetFrameClip(selectedNode.id, clip)}
            onUngroup={onUngroup}
            onRename={(name) => onRenameNode(selectedNode.id, name)}
            onDelete={() => onDeleteNodes([selectedNode.id])}
          />
        ) : (
          <>
            {tool === "frame" && <FramePresetBrowser onCreatePreset={onCreateFramePreset} />}
            <PageInspector
              key={view.active_page_id}
              pageId={view.active_page_id}
              pageName={view.page_name}
              pageWidth={view.page_width}
              pageHeight={view.page_height}
              pageSurface={view.page_surface}
              pageBackground={view.page_background}
              guides={view.guides}
              guidesVisible={view.guides_visible}
              commitPendingRef={commitPendingRef}
              onRename={(name) => onRenameNode(view.active_page_id, name)}
              onResize={(w, h) => onResizePage(view.active_page_id, w, h)}
              onPreviewResize={(w, h) => onPreviewResizePage(view.active_page_id, w, h)}
              onBackgroundChange={(rgba) => onSetFill([view.active_page_id], rgba)}
              onPreviewBackgroundChange={(rgba) => onPreviewSetFill([view.active_page_id], rgba)}
              onClearPreview={onClearPreview}
              onToggleGuides={onToggleGuides}
              onDeleteGuide={(guideId) => onDeleteGuide(view.active_page_id, guideId)}
            />
          </>
        )}
      </div>
    </aside>
  );
}

type NodeField = "name" | "x" | "y" | "w" | "h" | "rot";

interface NodeInspectorProps {
  node: NonNullable<EditorViewState["selected_node"]>;
  commitPendingRef: RefObject<(() => void) | null>;
  onTransformChange: (patch: InspectorTransformPatch) => void;
  onPreviewTransformChange: (patch: InspectorTransformPatch) => void;
  onFillChange: (rgba: RgbaColor) => void;
  onPreviewFillChange: (rgba: RgbaColor) => void;
  onClearFill: () => void;
  onPreviewClearFill: () => void;
  onClearPreview: () => void;
  onClipChange: (clipContent: boolean) => void;
  onUngroup: () => void;
  onRename: (name: string) => void;
  onDelete: () => void;
}

function NodeInspector({
  node,
  commitPendingRef,
  onTransformChange,
  onPreviewTransformChange,
  onFillChange,
  onPreviewFillChange,
  onClearFill,
  onPreviewClearFill,
  onClearPreview,
  onClipChange,
  onUngroup,
  onRename,
  onDelete,
}: NodeInspectorProps) {
  const isLocked = Boolean(node.effectively_locked ?? node.locked);

  const [name, setName] = useState(node.name);
  const [x, setX] = useState(() => formatNum(node.x));
  const [y, setY] = useState(() => formatNum(node.y));
  const [w, setW] = useState(() => formatNum(node.width));
  const [h, setH] = useState(() => formatNum(node.height));
  const [rot, setRot] = useState(() => formatNum(node.rotation_deg));

  const focusedFieldRef = useRef<NodeField | null>(null);
  const dirtyFieldsRef = useRef<Set<NodeField>>(new Set());
  const fillCommitRef = useRef<(() => void) | null>(null);

  // Sync non-dirty / unfocused fields whenever authoritative Rust state updates (drag, undo/redo, another field commit)
  useEffect(() => {
    const syncField = (field: NodeField, authoritative: string, setter: (val: string) => void) => {
      if (focusedFieldRef.current !== field && !dirtyFieldsRef.current.has(field)) {
        setter(authoritative);
      }
    };
    syncField("name", node.name, setName);
    syncField("x", formatNum(node.x), setX);
    syncField("y", formatNum(node.y), setY);
    syncField("w", formatNum(node.width), setW);
    syncField("h", formatNum(node.height), setH);
    syncField("rot", formatNum(node.rotation_deg), setRot);
  }, [node]);

  const commitNameIfDirty = useCallback(() => {
    if (isLocked) return;
    if (!dirtyFieldsRef.current.has("name")) return;
    dirtyFieldsRef.current.delete("name");
    const trimmed = name.trim();
    if (trimmed && trimmed !== node.name) {
      onRename(trimmed);
    } else {
      setName(node.name);
    }
  }, [isLocked, name, node.name, onRename]);

  const commitNumericFields = useCallback(
    (explicitField?: Exclude<NodeField, "name">) => {
      if (isLocked) return;
      const targets = new Set<Exclude<NodeField, "name">>();
      if (explicitField) {
        if (dirtyFieldsRef.current.has(explicitField)) {
          targets.add(explicitField);
        }
      } else {
        for (const f of dirtyFieldsRef.current) {
          if (f !== "name") targets.add(f);
        }
      }
      if (targets.size === 0) return;

      const draftValues: Record<Exclude<NodeField, "name">, string> = { x, y, w, h, rot };
      const setters: Record<Exclude<NodeField, "name">, (val: string) => void> = {
        x: setX,
        y: setY,
        w: setW,
        h: setH,
        rot: setRot,
      };
      const authoritative: Record<Exclude<NodeField, "name">, number> = {
        x: node.x,
        y: node.y,
        w: node.width,
        h: node.height,
        rot: node.rotation_deg,
      };
      const patchKeys: Record<Exclude<NodeField, "name">, keyof InspectorTransformPatch> = {
        x: "x",
        y: "y",
        w: "width",
        h: "height",
        rot: "rotationDeg",
      };

      const patch: InspectorTransformPatch = {};
      let hasChange = false;

      for (const field of targets) {
        dirtyFieldsRef.current.delete(field);
        const raw = draftValues[field];
        const parsed = Number.parseFloat(raw);
        const minOk = field === "w" || field === "h" ? parsed >= 1 : true;
        if (
          Number.isFinite(parsed) &&
          minOk &&
          parsed !== authoritative[field] &&
          raw !== formatNum(authoritative[field])
        ) {
          patch[patchKeys[field]] = parsed;
          hasChange = true;
        } else {
          setters[field](formatNum(authoritative[field]));
        }
      }

      if (hasChange) {
        onTransformChange(patch);
      } else {
        onClearPreview();
      }
    },
    [h, isLocked, node, onClearPreview, onTransformChange, rot, w, x, y],
  );

  const emitPreviewTransform = useCallback(
    (overrides?: Partial<Record<Exclude<NodeField, "name">, string>>) => {
      if (isLocked) return;
      const draftValues: Record<Exclude<NodeField, "name">, string> = {
        x: overrides?.x ?? x,
        y: overrides?.y ?? y,
        w: overrides?.w ?? w,
        h: overrides?.h ?? h,
        rot: overrides?.rot ?? rot,
      };
      const authoritative: Record<Exclude<NodeField, "name">, number> = {
        x: node.x,
        y: node.y,
        w: node.width,
        h: node.height,
        rot: node.rotation_deg,
      };
      const patchKeys: Record<Exclude<NodeField, "name">, keyof InspectorTransformPatch> = {
        x: "x",
        y: "y",
        w: "width",
        h: "height",
        rot: "rotationDeg",
      };

      const patch: InspectorTransformPatch = {};
      let hasChange = false;
      for (const field of dirtyFieldsRef.current) {
        if (field === "name") continue;
        const raw = draftValues[field];
        const parsed = Number.parseFloat(raw);
        const minOk = field === "w" || field === "h" ? parsed >= 1 : true;
        if (
          Number.isFinite(parsed) &&
          minOk &&
          parsed !== authoritative[field] &&
          raw !== formatNum(authoritative[field])
        ) {
          patch[patchKeys[field]] = parsed;
          hasChange = true;
        }
      }

      if (hasChange) {
        onPreviewTransformChange(patch);
      } else {
        onClearPreview();
      }
    },
    [h, isLocked, node, onClearPreview, onPreviewTransformChange, rot, w, x, y],
  );

  useEffect(() => {
    commitPendingRef.current = () => {
      commitNameIfDirty();
      commitNumericFields();
      fillCommitRef.current?.();
    };
    return () => {
      commitPendingRef.current = null;
    };
  }, [commitNameIfDirty, commitNumericFields, commitPendingRef]);

  const revertField = (field: NodeField) => {
    dirtyFieldsRef.current.delete(field);
    switch (field) {
      case "name":
        setName(node.name);
        break;
      case "x":
        setX(formatNum(node.x));
        emitPreviewTransform({ x: formatNum(node.x) });
        break;
      case "y":
        setY(formatNum(node.y));
        emitPreviewTransform({ y: formatNum(node.y) });
        break;
      case "w":
        setW(formatNum(node.width));
        emitPreviewTransform({ w: formatNum(node.width) });
        break;
      case "h":
        setH(formatNum(node.height));
        emitPreviewTransform({ h: formatNum(node.height) });
        break;
      case "rot":
        setRot(formatNum(node.rotation_deg));
        emitPreviewTransform({ rot: formatNum(node.rotation_deg) });
        break;
    }
  };

  return (
    <div className="space-y-4 p-3 text-xs">
      <div className="space-y-1.5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-1.5">
            <span className="text-[11px] font-medium text-muted-foreground capitalize">
              {node.kind}
            </span>
            {isLocked && (
              <span
                className="inline-flex items-center gap-1 rounded border border-warning/35 bg-warning/10 px-1.5 py-0.5 text-[10px] text-warning"
                title={node.locked ? "Locked layer" : "Locked by parent container"}
              >
                <Lock className="size-2.5" />
                {node.locked ? "Locked" : "Inherited lock"}
              </span>
            )}
          </div>
          <Button
            variant="ghost"
            size="icon"
            disabled={isLocked}
            className="h-6 w-6 text-muted-foreground hover:text-destructive"
            onClick={onDelete}
            title={isLocked ? "Unlock layer to delete" : "Delete (Del)"}
          >
            <Trash2 />
          </Button>
        </div>
        <Input
          aria-label="Layer name"
          value={name}
          disabled={isLocked}
          onFocus={() => {
            focusedFieldRef.current = "name";
          }}
          onChange={(e) => {
            dirtyFieldsRef.current.add("name");
            setName(e.target.value);
          }}
          onBlur={() => {
            focusedFieldRef.current = null;
            commitNameIfDirty();
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              commitNameIfDirty();
            } else if (e.key === "Escape") {
              revertField("name");
              (e.target as HTMLInputElement).blur();
            }
          }}
        />
      </div>

      <div className="space-y-1.5">
        <div className="text-[11px] font-medium text-muted-foreground">Transform</div>
        <div className="grid grid-cols-2 gap-2">
          <label className="space-y-1">
            <span className="text-[10px] text-muted-foreground">X</span>
            <Input
              type="number"
              step="any"
              aria-label="X"
              value={x}
              disabled={isLocked}
              onFocus={() => {
                focusedFieldRef.current = "x";
              }}
              onChange={(e) => {
                dirtyFieldsRef.current.add("x");
                setX(e.target.value);
                emitPreviewTransform({ x: e.target.value });
              }}
              onBlur={() => {
                focusedFieldRef.current = null;
                commitNumericFields("x");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitNumericFields("x");
                } else if (e.key === "Escape") {
                  revertField("x");
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
          <label className="space-y-1">
            <span className="text-[10px] text-muted-foreground">Y</span>
            <Input
              type="number"
              step="any"
              aria-label="Y"
              value={y}
              disabled={isLocked}
              onFocus={() => {
                focusedFieldRef.current = "y";
              }}
              onChange={(e) => {
                dirtyFieldsRef.current.add("y");
                setY(e.target.value);
                emitPreviewTransform({ y: e.target.value });
              }}
              onBlur={() => {
                focusedFieldRef.current = null;
                commitNumericFields("y");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitNumericFields("y");
                } else if (e.key === "Escape") {
                  revertField("y");
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
          <label className="space-y-1">
            <span className="text-[10px] text-muted-foreground">W</span>
            <Input
              type="number"
              step="any"
              min={1}
              aria-label="W"
              value={w}
              disabled={isLocked}
              onFocus={() => {
                focusedFieldRef.current = "w";
              }}
              onChange={(e) => {
                dirtyFieldsRef.current.add("w");
                setW(e.target.value);
                emitPreviewTransform({ w: e.target.value });
              }}
              onBlur={() => {
                focusedFieldRef.current = null;
                commitNumericFields("w");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitNumericFields("w");
                } else if (e.key === "Escape") {
                  revertField("w");
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
          <label className="space-y-1">
            <span className="text-[10px] text-muted-foreground">H</span>
            <Input
              type="number"
              step="any"
              min={1}
              aria-label="H"
              value={h}
              disabled={isLocked}
              onFocus={() => {
                focusedFieldRef.current = "h";
              }}
              onChange={(e) => {
                dirtyFieldsRef.current.add("h");
                setH(e.target.value);
                emitPreviewTransform({ h: e.target.value });
              }}
              onBlur={() => {
                focusedFieldRef.current = null;
                commitNumericFields("h");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitNumericFields("h");
                } else if (e.key === "Escape") {
                  revertField("h");
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
          <label className="col-span-2 space-y-1">
            <span className="text-[10px] text-muted-foreground">Rotation (°)</span>
            <Input
              type="number"
              step="any"
              aria-label="Rotation"
              value={rot}
              disabled={isLocked}
              onFocus={() => {
                focusedFieldRef.current = "rot";
              }}
              onChange={(e) => {
                dirtyFieldsRef.current.add("rot");
                setRot(e.target.value);
                emitPreviewTransform({ rot: e.target.value });
              }}
              onBlur={() => {
                focusedFieldRef.current = null;
                commitNumericFields("rot");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitNumericFields("rot");
                } else if (e.key === "Escape") {
                  revertField("rot");
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
        </div>
      </div>

      {node.kind === "frame" && (
        <>
          <div className="space-y-1">
            <span className="text-[11px] text-muted-foreground">Preset</span>
            <FramePresetSelect
              width={node.width}
              height={node.height}
              disabled={isLocked}
              onApply={(w, h) => onTransformChange({ width: w, height: h })}
            />
          </div>
          <label
            className={`flex items-center justify-between rounded border border-border bg-muted/40 px-2.5 py-1.5 text-[11px] text-muted-foreground ${
              isLocked ? "opacity-50 cursor-not-allowed" : "cursor-pointer"
            }`}
          >
            <span>Clip content</span>
            <input
              type="checkbox"
              checked={Boolean(node.clip_content)}
              disabled={isLocked}
              onChange={(e) => onClipChange(e.target.checked)}
              className="h-3.5 w-3.5 accent-primary cursor-pointer disabled:cursor-not-allowed"
            />
          </label>
        </>
      )}

      {node.kind === "group" && (
        <Button
          variant="outline"
          size="sm"
          disabled={isLocked}
          className="h-7 w-full justify-start text-[11px]"
          onClick={onUngroup}
        >
          <Ungroup className="size-3.5" />
          Ungroup (Ctrl+Shift+G)
        </Button>
      )}

      {node.kind !== "group" && (
        <FillSection
          key={node.id}
          label="Fill"
          fill={node.fill ?? null}
          allowNone={node.kind === "frame"}
          canClear={node.kind === "frame" && Boolean(node.fill)}
          mixed={false}
          disabled={isLocked}
          commitRef={fillCommitRef}
          onSolidChange={onFillChange}
          onPreviewSolid={onPreviewFillChange}
          onClear={onClearFill}
          onPreviewClear={onPreviewClearFill}
          onClearPreview={onClearPreview}
        />
      )}
    </div>
  );
}

interface PageInspectorProps {
  pageId: string;
  pageName: string;
  pageWidth: number;
  pageHeight: number;
  pageSurface: string;
  pageBackground: RgbaColor;
  guides: EditorViewState["guides"];
  guidesVisible: boolean;
  commitPendingRef: RefObject<(() => void) | null>;
  onRename: (name: string) => void;
  onResize: (width: number, height: number) => void;
  onPreviewResize: (width: number, height: number) => void;
  onBackgroundChange: (rgba: RgbaColor) => void;
  onPreviewBackgroundChange: (rgba: RgbaColor) => void;
  onClearPreview: () => void;
  onToggleGuides: () => void;
  onDeleteGuide: (guideId: string) => void;
}

type PageField = "name" | "width" | "height";

function PageInspector({
  pageId,
  pageName,
  pageWidth,
  pageHeight,
  pageSurface,
  pageBackground,
  guides,
  guidesVisible,
  commitPendingRef,
  onRename,
  onResize,
  onPreviewResize,
  onBackgroundChange,
  onPreviewBackgroundChange,
  onClearPreview,
  onToggleGuides,
  onDeleteGuide,
}: PageInspectorProps) {
  const [name, setName] = useState(pageName);
  const [w, setW] = useState(() => formatNum(pageWidth));
  const [h, setH] = useState(() => formatNum(pageHeight));

  const focusedRef = useRef<PageField | null>(null);
  const dirtyRef = useRef<Set<PageField>>(new Set());
  const bgCommitRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    if (focusedRef.current !== "name" && !dirtyRef.current.has("name")) setName(pageName);
    if (focusedRef.current !== "width" && !dirtyRef.current.has("width"))
      setW(formatNum(pageWidth));
    if (focusedRef.current !== "height" && !dirtyRef.current.has("height"))
      setH(formatNum(pageHeight));
  }, [pageHeight, pageName, pageWidth]);

  const commitName = useCallback(() => {
    if (!dirtyRef.current.has("name")) return;
    dirtyRef.current.delete("name");
    const trimmed = name.trim();
    if (trimmed && trimmed !== pageName) {
      onRename(trimmed);
    } else {
      setName(pageName);
    }
  }, [name, onRename, pageName]);

  const commitSize = useCallback(
    (explicit?: "width" | "height") => {
      const targets = new Set<"width" | "height">();
      if (explicit) {
        if (dirtyRef.current.has(explicit)) targets.add(explicit);
      } else {
        if (dirtyRef.current.has("width")) targets.add("width");
        if (dirtyRef.current.has("height")) targets.add("height");
      }
      if (targets.size === 0) return;

      let nextW = pageWidth;
      let nextH = pageHeight;
      let changed = false;

      if (targets.has("width")) {
        dirtyRef.current.delete("width");
        const parsed = Number.parseFloat(w);
        if (Number.isFinite(parsed) && parsed >= 1 && parsed !== pageWidth) {
          nextW = parsed;
          changed = true;
        } else {
          setW(formatNum(pageWidth));
        }
      }
      if (targets.has("height")) {
        dirtyRef.current.delete("height");
        const parsed = Number.parseFloat(h);
        if (Number.isFinite(parsed) && parsed >= 1 && parsed !== pageHeight) {
          nextH = parsed;
          changed = true;
        } else {
          setH(formatNum(pageHeight));
        }
      }
      if (changed) {
        onResize(nextW, nextH);
      } else {
        onClearPreview();
      }
    },
    [h, onClearPreview, onResize, pageHeight, pageWidth, w],
  );

  const emitPreviewSize = useCallback(
    (nextWStr: string, nextHStr: string) => {
      const parsedW = dirtyRef.current.has("width") ? Number.parseFloat(nextWStr) : pageWidth;
      const parsedH = dirtyRef.current.has("height") ? Number.parseFloat(nextHStr) : pageHeight;
      const effW = Number.isFinite(parsedW) && parsedW >= 1 ? parsedW : pageWidth;
      const effH = Number.isFinite(parsedH) && parsedH >= 1 ? parsedH : pageHeight;
      if (effW !== pageWidth || effH !== pageHeight) {
        onPreviewResize(effW, effH);
      } else {
        onClearPreview();
      }
    },
    [onClearPreview, onPreviewResize, pageHeight, pageWidth],
  );

  useEffect(() => {
    commitPendingRef.current = () => {
      commitName();
      commitSize();
      bgCommitRef.current?.();
    };
    return () => {
      commitPendingRef.current = null;
    };
  }, [commitName, commitPendingRef, commitSize]);

  return (
    <div className="space-y-4 p-3 text-xs">
      <div className="space-y-2">
        <div className="text-[11px] font-medium text-muted-foreground">Page</div>
        <label className="block space-y-1">
          <span className="text-[10px] text-muted-foreground">Name</span>
          <Input
            aria-label="Page name"
            value={name}
            onFocus={() => {
              focusedRef.current = "name";
            }}
            onChange={(e) => {
              dirtyRef.current.add("name");
              setName(e.target.value);
            }}
            onBlur={() => {
              focusedRef.current = null;
              commitName();
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") commitName();
              if (e.key === "Escape") {
                dirtyRef.current.delete("name");
                setName(pageName);
                (e.target as HTMLInputElement).blur();
              }
            }}
          />
        </label>

        <div className="grid grid-cols-2 gap-2">
          <label className="space-y-1">
            <span className="text-[10px] text-muted-foreground">W</span>
            <Input
              type="number"
              step="any"
              min={1}
              aria-label="Page width"
              disabled={pageSurface === "infinite"}
              value={w}
              onFocus={() => {
                focusedRef.current = "width";
              }}
              onChange={(e) => {
                dirtyRef.current.add("width");
                setW(e.target.value);
                emitPreviewSize(e.target.value, h);
              }}
              onBlur={() => {
                focusedRef.current = null;
                commitSize("width");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitSize("width");
                if (e.key === "Escape") {
                  dirtyRef.current.delete("width");
                  const resetW = formatNum(pageWidth);
                  setW(resetW);
                  emitPreviewSize(resetW, h);
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
          <label className="space-y-1">
            <span className="text-[10px] text-muted-foreground">H</span>
            <Input
              type="number"
              step="any"
              min={1}
              aria-label="Page height"
              disabled={pageSurface === "infinite"}
              value={h}
              onFocus={() => {
                focusedRef.current = "height";
              }}
              onChange={(e) => {
                dirtyRef.current.add("height");
                setH(e.target.value);
                emitPreviewSize(w, e.target.value);
              }}
              onBlur={() => {
                focusedRef.current = null;
                commitSize("height");
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitSize("height");
                if (e.key === "Escape") {
                  dirtyRef.current.delete("height");
                  const resetH = formatNum(pageHeight);
                  setH(resetH);
                  emitPreviewSize(w, resetH);
                  (e.target as HTMLInputElement).blur();
                }
              }}
            />
          </label>
        </div>
        {pageSurface === "infinite" && (
          <p className="text-[11px] text-muted-foreground">Infinite canvas — no fixed page size.</p>
        )}
      </div>

      <FillSection
        key={pageId}
        label={pageSurface === "infinite" ? "Canvas background" : "Background"}
        fill={pageBackground}
        allowNone={false}
        canClear={false}
        mixed={false}
        disabled={false}
        commitRef={bgCommitRef}
        onSolidChange={onBackgroundChange}
        onPreviewSolid={onPreviewBackgroundChange}
        onClearPreview={onClearPreview}
      />

      {guides.length > 0 && (
        <div>
          <div className="mb-1.5 flex items-center justify-between text-[11px] font-medium text-muted-foreground">
            <span>Guides ({guides.length})</span>
            <button
              type="button"
              onClick={onToggleGuides}
              className="text-[10px] text-primary hover:underline cursor-pointer"
            >
              {guidesVisible ? "Hide" : "Show"}
            </button>
          </div>
          <div className="space-y-1">
            {guides.map((g) => (
              <div
                key={g.id}
                className="flex items-center justify-between rounded border border-border bg-muted/40 px-2 py-1 text-[11px]"
              >
                <span className="font-mono text-muted-foreground">
                  {g.axis === "vertical" ? "X" : "Y"} {Math.round(g.position * 10) / 10}
                </span>
                <button
                  type="button"
                  onClick={() => onDeleteGuide(g.id)}
                  aria-label="Delete guide"
                  className="text-muted-foreground hover:text-destructive cursor-pointer"
                >
                  <Trash2 className="size-3" />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      <p className="text-[11px] leading-relaxed text-muted-foreground">
        Press <kbd className="rounded bg-secondary px-1 py-0.5 text-muted-foreground">R</kbd> or
        select Rectangle to draw on {pageName}. Drag from rulers to add guides; use{" "}
        <kbd className="rounded bg-secondary px-1 py-0.5 text-muted-foreground">Shift</kbd>/
        <kbd className="rounded bg-secondary px-1 py-0.5 text-muted-foreground">Ctrl</kbd> or
        marquee to select.
      </p>
    </div>
  );
}

interface MultiSelectInspectorProps {
  view: EditorViewState;
  commitPendingRef: RefObject<(() => void) | null>;
  onSetFill: (nodeIds: string[], fill: RgbaColor) => void;
  onPreviewSetFill: (nodeIds: string[], fill: RgbaColor) => void;
  onClearFill: (nodeIds: string[]) => void;
  onPreviewClearFill: (nodeIds: string[]) => void;
  onClearPreview: () => void;
  onDeleteNodes: (nodeIds: string[]) => void;
  onAlign: (option: string) => void;
  onDistribute: (axis: string) => void;
  onGroup: () => void;
}

function MultiSelectInspector({
  view,
  commitPendingRef,
  onSetFill,
  onPreviewSetFill,
  onClearFill,
  onPreviewClearFill,
  onClearPreview,
  onDeleteNodes,
  onAlign,
  onDistribute,
  onGroup,
}: MultiSelectInspectorProps) {
  const fillCommitRef = useRef<(() => void) | null>(null);
  const fillableCount = view.selection_fillable_count ?? 0;

  useEffect(() => {
    commitPendingRef.current = () => {
      fillCommitRef.current?.();
    };
    return () => {
      commitPendingRef.current = null;
    };
  }, [commitPendingRef]);

  return (
    <div className="space-y-4 p-3 text-xs">
      <div className="flex items-center justify-between">
        <span className="font-medium text-foreground">{view.selection.length} items selected</span>
        <Button
          variant="ghost"
          size="icon"
          className="h-6 w-6 text-muted-foreground hover:text-destructive"
          onClick={() => onDeleteNodes(view.selection)}
          title="Delete selection (Del)"
        >
          <Trash2 />
        </Button>
      </div>

      <div className="space-y-1.5">
        <div className="text-[11px] font-medium text-muted-foreground">Align</div>
        <div className="grid grid-cols-6 gap-1">
          <Button
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => onAlign("left")}
            title="Align Left"
            aria-label="Align Left"
          >
            <AlignStartVertical className="size-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => onAlign("center_x")}
            title="Align Horizontal Center"
            aria-label="Align Horizontal Center"
          >
            <AlignCenterVertical className="size-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => onAlign("right")}
            title="Align Right"
            aria-label="Align Right"
          >
            <AlignEndVertical className="size-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => onAlign("top")}
            title="Align Top"
            aria-label="Align Top"
          >
            <AlignStartHorizontal className="size-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => onAlign("middle_y")}
            title="Align Vertical Middle"
            aria-label="Align Vertical Middle"
          >
            <AlignCenterHorizontal className="size-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={() => onAlign("bottom")}
            title="Align Bottom"
            aria-label="Align Bottom"
          >
            <AlignEndHorizontal className="size-3.5" />
          </Button>
        </div>
      </div>

      {view.selection.length >= 3 && (
        <div className="space-y-1.5">
          <div className="text-[11px] font-medium text-muted-foreground">Distribute</div>
          <div className="grid grid-cols-2 gap-1.5">
            <Button
              variant="outline"
              size="sm"
              className="h-7 justify-start text-[11px]"
              onClick={() => onDistribute("horizontal")}
            >
              <AlignHorizontalSpaceBetween className="size-3.5" />
              Horizontal
            </Button>
            <Button
              variant="outline"
              size="sm"
              className="h-7 justify-start text-[11px]"
              onClick={() => onDistribute("vertical")}
            >
              <AlignVerticalSpaceBetween className="size-3.5" />
              Vertical
            </Button>
          </div>
        </div>
      )}

      {fillableCount > 0 && (
        <FillSection
          key={view.selection.join(",")}
          label="Fill"
          fill={view.selection_fill ?? null}
          allowNone={Boolean(view.selection_can_clear_fill)}
          canClear={Boolean(view.selection_can_clear_fill)}
          mixed={Boolean(view.selection_fill_mixed)}
          disabled={false}
          commitRef={fillCommitRef}
          onSolidChange={(rgba) => onSetFill(view.selection, rgba)}
          onPreviewSolid={(rgba) => onPreviewSetFill(view.selection, rgba)}
          onClear={() => onClearFill(view.selection)}
          onPreviewClear={() => onPreviewClearFill(view.selection)}
          onClearPreview={onClearPreview}
        />
      )}

      <div className="pt-1">
        <Button
          variant="outline"
          size="sm"
          className="h-7 w-full justify-start text-[11px]"
          onClick={onGroup}
        >
          <Group className="size-3.5" />
          Group Selection (Ctrl+G)
        </Button>
      </div>
    </div>
  );
}

interface FillSectionProps {
  label: string;
  fill: RgbaColor | null;
  allowNone: boolean;
  canClear: boolean;
  mixed: boolean;
  disabled: boolean;
  commitRef: RefObject<(() => void) | null>;
  onSolidChange: (rgba: RgbaColor) => void;
  onPreviewSolid?: (rgba: RgbaColor) => void;
  onClear?: () => void;
  onPreviewClear?: () => void;
  onClearPreview?: () => void;
}

// Fallback solid mirrors the Rust core appearance contract
// (`src/lib/appearance.ts`); never reintroduce an independent literal.
const DEFAULT_FALLBACK_SOLID = DEFAULT_FILL;

function FillSection({
  label,
  fill,
  allowNone,
  canClear,
  mixed,
  disabled,
  commitRef,
  onSolidChange,
  onPreviewSolid,
  onClear,
  onPreviewClear,
  onClearPreview,
}: FillSectionProps) {
  const effectiveSolid = fill ?? DEFAULT_FALLBACK_SOLID;
  const authoritativeHex = mixed ? "" : fill ? rgbaToHex(fill) : "";
  const authoritativeAlpha = mixed ? "" : fill ? alphaToPercentString(fill.a) : "100";

  const [hex, setHex] = useState(authoritativeHex);
  const [alphaPct, setAlphaPct] = useState(authoritativeAlpha);

  const focusedRef = useRef<"hex" | "alpha" | null>(null);
  const dirtyRef = useRef<Set<"hex" | "alpha">>(new Set());
  const colorInputRef = useRef<HTMLInputElement | null>(null);
  const previewedColorRef = useRef<RgbaColor | null>(null);
  // The complete RGBA currently being previewed. Alpha.7 flicker fix:
  // preview and commit must operate on ONE pending color derived from
  // both field texts, never on the stale committed `fill` prop for one
  // channel while the other channel is mid-edit.
  const pendingColorRef = useRef<RgbaColor | null>(null);

  const pendingFromTexts = useCallback(
    (hexText: string, alphaText: string): RgbaColor => {
      const trimmed = hexText.trim();
      const parsedHex = trimmed ? hexToRgba(trimmed) : null;
      const cleanLen = trimmed.replace(/^#/, "").length;
      const rgbSource =
        (dirtyRef.current.has("hex") ? parsedHex : null) ??
        previewedColorRef.current ??
        fill ??
        DEFAULT_FALLBACK_SOLID;
      let a: number;
      if (dirtyRef.current.has("hex") && parsedHex && cleanLen === 8) {
        a = parsedHex.a;
      } else if (dirtyRef.current.has("alpha")) {
        const parsed = Number.parseFloat(alphaText);
        a = Number.isFinite(parsed)
          ? Math.round((Math.max(0, Math.min(100, parsed)) / 100) * 255)
          : (fill?.a ?? 255);
      } else {
        a = fill?.a ?? 255;
      }
      return { r: rgbSource.r, g: rgbSource.g, b: rgbSource.b, a };
    },
    [fill],
  );

  // Native color picker: `input` fires continuously while picking (route
  // to transient preview), `change` fires once when the picker closes
  // (the single commit, hence one undo step per completed color edit).
  // The controlled value snaps back to the authoritative fill after each
  // preview render, so the commit reads the last previewed color.
  useEffect(() => {
    const el = colorInputRef.current;
    if (!el) return;
    const onPickerChange = () => {
      if (disabled) return;
      const nextColor =
        pendingColorRef.current ??
        previewedColorRef.current ??
        (() => {
          const picked = hexToRgba(el.value);
          if (!picked) return null;
          const alphaFromText = dirtyRef.current.has("alpha")
            ? Number.parseFloat(alphaPct)
            : Number.NaN;
          return {
            ...picked,
            a: Number.isFinite(alphaFromText)
              ? Math.round((Math.max(0, Math.min(100, alphaFromText)) / 100) * 255)
              : fill
                ? fill.a
                : 255,
          };
        })();
      if (!nextColor) return;
      previewedColorRef.current = null;
      pendingColorRef.current = null;
      if (mixed || !fill || !sameRgba(nextColor, fill)) {
        onSolidChange(nextColor);
        onClearPreview?.();
      }
    };
    el.addEventListener("change", onPickerChange);
    return () => el.removeEventListener("change", onPickerChange);
  }, [alphaPct, disabled, fill, mixed, onClearPreview, onSolidChange]);

  useEffect(() => {
    if (focusedRef.current !== "hex" && !dirtyRef.current.has("hex")) {
      setHex(authoritativeHex);
    }
    if (focusedRef.current !== "alpha" && !dirtyRef.current.has("alpha")) {
      setAlphaPct(authoritativeAlpha);
    }
  }, [authoritativeAlpha, authoritativeHex]);

  // One unified commit for both fields: commits exactly the previewed
  // pending RGBA as a single transaction (or clears the fill for an
  // emptied hex field). Blur/Enter on either field and the shell's
  // commitInspectorRef all funnel here, so preview-to-commit is atomic
  // and a completed edit is one history entry. If the engine already
  // resolved this preview (selection-driven resolve), the pending
  // color now equals the committed fill and this is a no-op.
  const commitFill = useCallback(() => {
    if (disabled || dirtyRef.current.size === 0) return;
    const hexDirty = dirtyRef.current.has("hex");
    dirtyRef.current.clear();
    if (hexDirty && !hex.trim()) {
      pendingColorRef.current = null;
      previewedColorRef.current = null;
      if (allowNone && canClear && onClear) {
        onClear();
      } else {
        setHex(authoritativeHex);
      }
      return;
    }
    const pending = pendingColorRef.current ?? pendingFromTexts(hex, alphaPct);
    pendingColorRef.current = null;
    previewedColorRef.current = null;
    if (mixed || !fill || !sameRgba(pending, fill)) {
      setHex(rgbaToHex(pending));
      setAlphaPct(alphaToPercentString(pending.a));
      onSolidChange(pending);
    } else {
      setHex(authoritativeHex);
      setAlphaPct(authoritativeAlpha);
    }
  }, [
    alphaPct,
    allowNone,
    authoritativeAlpha,
    authoritativeHex,
    canClear,
    disabled,
    fill,
    hex,
    mixed,
    onClear,
    onSolidChange,
    pendingFromTexts,
  ]);

  // Escape cancels one field's edit; the other field's pending edit (if
  // any) stays previewed from the committed fill for the cancelled
  // channel.
  const cancelField = useCallback(
    (field: "hex" | "alpha") => {
      dirtyRef.current.delete(field);
      if (field === "hex") {
        setHex(authoritativeHex);
      } else {
        setAlphaPct(authoritativeAlpha);
      }
      if (dirtyRef.current.size > 0) {
        const pending = pendingFromTexts(
          field === "hex" ? authoritativeHex : hex,
          field === "alpha" ? authoritativeAlpha : alphaPct,
        );
        pendingColorRef.current = pending;
        onPreviewSolid?.(pending);
      } else {
        pendingColorRef.current = null;
        onClearPreview?.();
      }
    },
    [
      alphaPct,
      authoritativeAlpha,
      authoritativeHex,
      hex,
      onClearPreview,
      onPreviewSolid,
      pendingFromTexts,
    ],
  );

  useEffect(() => {
    commitRef.current = () => {
      commitFill();
    };
    return () => {
      commitRef.current = null;
    };
  }, [commitFill, commitRef]);

  const isNone = !mixed && fill === null;

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-1.5">
          <span className="text-[11px] font-medium text-muted-foreground">{label}</span>
          {mixed && (
            <span className="rounded bg-secondary px-1.5 py-0.5 text-[10px] text-muted-foreground">
              Mixed
            </span>
          )}
        </div>
        {allowNone && (
          <div className="flex overflow-hidden rounded border border-border text-[10px]">
            <button
              type="button"
              disabled={disabled || isNone}
              onClick={() => onClear?.()}
              className={`px-1.5 py-0.5 cursor-pointer disabled:cursor-not-allowed ${
                isNone
                  ? "bg-secondary font-medium text-foreground"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground"
              }`}
            >
              None
            </button>
            <button
              type="button"
              disabled={disabled || (!isNone && !mixed)}
              onClick={() => onSolidChange(effectiveSolid)}
              className={`px-1.5 py-0.5 cursor-pointer disabled:cursor-not-allowed ${
                !isNone && !mixed
                  ? "bg-secondary font-medium text-foreground"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground"
              }`}
            >
              Solid
            </button>
          </div>
        )}
      </div>

      <div className="flex items-center gap-1.5">
        <div className="relative h-7 w-8 shrink-0">
          <input
            ref={colorInputRef}
            type="color"
            aria-label={`${label} color picker`}
            disabled={disabled}
            value={rgbaToHexOpaque(effectiveSolid)}
            onInput={(e) => {
              const picked = hexToRgba(e.currentTarget.value);
              if (!picked) return;
              const alphaFromText = dirtyRef.current.has("alpha")
                ? Number.parseFloat(alphaPct)
                : Number.NaN;
              const nextColor = {
                ...picked,
                a: Number.isFinite(alphaFromText)
                  ? Math.round((Math.max(0, Math.min(100, alphaFromText)) / 100) * 255)
                  : fill
                    ? fill.a
                    : 255,
              };
              dirtyRef.current.delete("hex");
              previewedColorRef.current = nextColor;
              pendingColorRef.current = nextColor;
              setHex(rgbaToHex(nextColor));
              setAlphaPct(alphaToPercentString(nextColor.a));
              if (onPreviewSolid) {
                onPreviewSolid(nextColor);
              } else {
                onSolidChange(nextColor);
              }
            }}
            className="h-7 w-8 cursor-pointer rounded border border-input bg-transparent p-0.5 disabled:cursor-not-allowed disabled:opacity-45"
          />
          {isNone && (
            <button
              type="button"
              disabled={disabled}
              title="Transparent (click to add solid fill)"
              onClick={() => onSolidChange(DEFAULT_FALLBACK_SOLID)}
              className="absolute inset-0.5 rounded-[3px] border border-border bg-[repeating-conic-gradient(#27272a_0%_25%,#18181b_0%_50%)] bg-size-[8px_8px] cursor-pointer disabled:cursor-not-allowed"
              aria-label="Enable solid fill"
            />
          )}
        </div>

        <Input
          aria-label={`${label} hex`}
          value={hex}
          disabled={disabled}
          placeholder={mixed ? "Mixed" : isNone ? "None" : "#RRGGBB"}
          onFocus={() => {
            focusedRef.current = "hex";
          }}
          onChange={(e) => {
            dirtyRef.current.add("hex");
            const nextHex = e.target.value;
            setHex(nextHex);
            if (disabled) return;
            const trimmed = nextHex.trim();
            if (!trimmed) {
              pendingColorRef.current = null;
              if (allowNone && canClear && onPreviewClear) {
                onPreviewClear();
              } else {
                onClearPreview?.();
              }
              return;
            }
            if (!hexToRgba(trimmed)) {
              pendingColorRef.current = null;
              onClearPreview?.();
              return;
            }
            const pending = pendingFromTexts(nextHex, alphaPct);
            pendingColorRef.current = pending;
            if (mixed || !fill || !sameRgba(pending, fill)) {
              onPreviewSolid?.(pending);
            } else {
              onClearPreview?.();
            }
          }}
          onBlur={() => {
            focusedRef.current = null;
            commitFill();
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              commitFill();
            } else if (e.key === "Escape") {
              cancelField("hex");
              (e.target as HTMLInputElement).blur();
            }
          }}
          className="min-w-0 flex-1 font-mono uppercase"
        />

        <div className="relative w-14 shrink-0">
          <Input
            type="number"
            step="any"
            min={0}
            max={100}
            aria-label={`${label} opacity percent`}
            value={alphaPct}
            disabled={disabled}
            placeholder={mixed ? "Mix" : "100"}
            onFocus={() => {
              focusedRef.current = "alpha";
            }}
            onChange={(e) => {
              dirtyRef.current.add("alpha");
              const nextPct = e.target.value;
              setAlphaPct(nextPct);
              if (disabled) return;
              if (!Number.isFinite(Number.parseFloat(nextPct))) {
                pendingColorRef.current = null;
                onClearPreview?.();
                return;
              }
              const pending = pendingFromTexts(hex, nextPct);
              pendingColorRef.current = pending;
              if (mixed || !fill || !sameRgba(pending, fill)) {
                onPreviewSolid?.(pending);
              } else {
                onClearPreview?.();
              }
            }}
            onBlur={() => {
              focusedRef.current = null;
              commitFill();
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                commitFill();
              } else if (e.key === "Escape") {
                cancelField("alpha");
                (e.target as HTMLInputElement).blur();
              }
            }}
            className="pr-4 font-mono"
          />
          <span className="pointer-events-none absolute right-1.5 top-1/2 -translate-y-1/2 text-[10px] text-muted-foreground">
            %
          </span>
        </div>
      </div>

      <div className="grid grid-cols-8 gap-1 pt-0.5">
        {CURATED_SWATCHES.map((swatch) => (
          <button
            key={swatch}
            type="button"
            disabled={disabled}
            aria-label={`Set ${label.toLowerCase()} ${swatch}`}
            onClick={() => {
              const parsed = hexToRgba(swatch);
              if (!parsed) return;
              dirtyRef.current.delete("hex");
              dirtyRef.current.delete("alpha");
              pendingColorRef.current = null;
              previewedColorRef.current = null;
              setHex(swatch);
              setAlphaPct("100");
              onSolidChange(parsed);
            }}
            className="h-5 w-5 rounded border border-white/15 transition-transform hover:scale-110 cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed disabled:hover:scale-100"
            style={{ backgroundColor: swatch }}
          />
        ))}
      </div>
    </div>
  );
}
