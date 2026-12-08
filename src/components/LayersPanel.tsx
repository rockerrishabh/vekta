import {
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  Folder,
  Frame,
  Layers,
  Lock,
  Unlock,
} from "lucide-react";
import { useMemo, useRef, useState } from "react";

import type { LayerItemView } from "@/generated/editor-view";
import { rgbaToHex } from "@/lib/color";

interface LayersPanelProps {
  activePageId: string;
  pageName: string;
  editingScopeId: string;
  layers: LayerItemView[];
  selection: string[];
  onSelectLayer: (layerId: string, shiftKey: boolean) => void;
  onEnterScope: (containerId: string) => void;
  onRenameLayer: (layerId: string, name: string) => void;
  onToggleVisibility: (layerId: string, visible: boolean) => void;
  onToggleLocked: (layerId: string, locked: boolean) => void;
  onReparent: (nodeIds: string[], newParentId: string, index: number | null) => void;
}

type DropHint = {
  targetId: string;
  position: "before" | "inside" | "after";
};

function isAncestorOrSelf(
  layersById: Map<string, LayerItemView>,
  candidateAncestorIds: Set<string>,
  targetId: string,
): boolean {
  let cur: string | undefined = targetId;
  const visited = new Set<string>();
  while (cur && !visited.has(cur)) {
    visited.add(cur);
    if (candidateAncestorIds.has(cur)) return true;
    const item = layersById.get(cur);
    cur = item?.parent_id;
  }
  return false;
}

export function LayersPanel({
  activePageId,
  pageName,
  editingScopeId,
  layers,
  selection,
  onSelectLayer,
  onEnterScope,
  onRenameLayer,
  onToggleVisibility,
  onToggleLocked,
  onReparent,
}: LayersPanelProps) {
  const [collapsedIds, setCollapsedIds] = useState<Set<string>>(() => new Set());
  const [editingLayerId, setEditingLayerId] = useState<string | null>(null);
  const [draftName, setDraftName] = useState<string>("");
  const [draggedIds, setDraggedIds] = useState<string[]>([]);
  const draggedIdsRef = useRef<string[]>([]);
  const [dropHint, setDropHint] = useState<DropHint | null>(null);

  const layersById = useMemo(() => {
    const map = new Map<string, LayerItemView>();
    for (const layer of layers) {
      map.set(layer.id, layer);
    }
    return map;
  }, [layers]);

  const visibleRows = useMemo(() => {
    const out: LayerItemView[] = [];
    let hiddenBelowDepth: number | null = null;
    for (const layer of layers) {
      if (hiddenBelowDepth !== null) {
        if (layer.depth > hiddenBelowDepth) continue;
        hiddenBelowDepth = null;
      }
      out.push(layer);
      const isContainer = layer.kind === "frame" || layer.kind === "group";
      if (isContainer && layer.has_children && collapsedIds.has(layer.id)) {
        hiddenBelowDepth = layer.depth;
      }
    }
    return out;
  }, [collapsedIds, layers]);

  const toggleCollapse = (id: string) => {
    setCollapsedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  };

  const commitRename = (layer: LayerItemView) => {
    const trimmed = draftName.trim();
    setEditingLayerId(null);
    if (trimmed && trimmed !== layer.name) {
      onRenameLayer(layer.id, trimmed);
    }
  };

  const computeDropTarget = (target: LayerItemView, clientY: number, rect: DOMRect): DropHint => {
    const rel = (clientY - rect.top) / Math.max(1, rect.height);
    const isContainer = target.kind === "frame" || target.kind === "group";
    if (isContainer) {
      if (rel < 0.25) return { targetId: target.id, position: "before" };
      if (rel > 0.75) return { targetId: target.id, position: "after" };
      return { targetId: target.id, position: "inside" };
    }
    return rel < 0.5
      ? { targetId: target.id, position: "before" }
      : { targetId: target.id, position: "after" };
  };

  const handleDropOnTarget = (target: LayerItemView, hint: DropHint) => {
    const activeIds = draggedIdsRef.current.length > 0 ? draggedIdsRef.current : draggedIds;
    if (activeIds.length === 0) return;
    const draggedSet = new Set(activeIds);
    const destParentId = hint.position === "inside" ? target.id : target.parent_id;

    if (isAncestorOrSelf(layersById, draggedSet, destParentId)) {
      return;
    }

    if (hint.position === "inside") {
      // Drop inside container at top layer position (end of children list)
      onReparent(activeIds, destParentId, null);
      setCollapsedIds((prev) => {
        if (!prev.has(destParentId)) return prev;
        const next = new Set(prev);
        next.delete(destParentId);
        return next;
      });
      return;
    }

    const rawSlot =
      hint.position === "before" ? target.index_in_parent + 1 : target.index_in_parent;
    const movedBeforeSlot = activeIds.filter((id) => {
      const item = layersById.get(id);
      return item && item.parent_id === destParentId && item.index_in_parent < rawSlot;
    }).length;
    const finalIndex = Math.max(0, rawSlot - movedBeforeSlot);
    onReparent(activeIds, destParentId, finalIndex);
  };

  const scopeLayer = layersById.get(editingScopeId);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex h-8 shrink-0 items-center justify-between border-b border-border px-3 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
        <span className="flex items-center gap-1.5">
          <Layers className="size-3.5" />
          Layers
        </span>
        <span>{layers.length}</span>
      </div>

      <div
        className="flex-1 overflow-y-auto p-1.5"
        onDragOver={(e) => {
          const activeIds = draggedIdsRef.current.length > 0 ? draggedIdsRef.current : draggedIds;
          if (activeIds.length > 0 && e.target === e.currentTarget) {
            e.preventDefault();
            if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
          }
        }}
        onDrop={(e) => {
          const activeIds = draggedIdsRef.current.length > 0 ? draggedIdsRef.current : draggedIds;
          if (activeIds.length > 0 && e.target === e.currentTarget) {
            e.preventDefault();
            onReparent(activeIds, activePageId, 0);
            draggedIdsRef.current = [];
            setDraggedIds([]);
            setDropHint(null);
          }
        }}
      >
        <div className="mb-1 flex items-center justify-between rounded px-2 py-1 text-[11px] font-medium text-zinc-400">
          <span className="truncate">{pageName}</span>
          {scopeLayer && (
            <span className="ml-1 truncate rounded bg-zinc-800 px-1.5 py-0.5 text-[9px] text-cyan-300">
              In {scopeLayer.name}
            </span>
          )}
        </div>

        {layers.length === 0 ? (
          <div className="px-2 py-3 text-[11px] text-zinc-500">
            No shapes yet. Press <kbd className="rounded bg-zinc-800 px-1">R</kbd> or{" "}
            <kbd className="rounded bg-zinc-800 px-1">F</kbd> to draw on {pageName}.
          </div>
        ) : (
          <div className="space-y-0.5">
            {visibleRows.map((layer) => {
              const isContainer = layer.kind === "frame" || layer.kind === "group";
              const isCollapsed = collapsedIds.has(layer.id);
              const isEditing = editingLayerId === layer.id;
              const isScope = layer.id === editingScopeId;
              const hintHere = dropHint?.targetId === layer.id ? dropHint.position : null;

              return (
                <div
                  key={layer.id}
                  data-layer-id={layer.id}
                  data-layer-name={layer.name}
                  draggable={!isEditing && !layer.effectively_locked}
                  onDragStart={(e) => {
                    const moving = selection.includes(layer.id) ? selection : [layer.id];
                    draggedIdsRef.current = moving;
                    setDraggedIds(moving);
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/vekta-layer", layer.id);
                    e.dataTransfer.setData("text/plain", layer.id);
                  }}
                  onDragOver={(e) => {
                    const activeIds =
                      draggedIdsRef.current.length > 0 ? draggedIdsRef.current : draggedIds;
                    if (activeIds.length === 0) return;
                    e.preventDefault();
                    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
                    const hint = computeDropTarget(
                      layer,
                      e.clientY,
                      e.currentTarget.getBoundingClientRect(),
                    );
                    setDropHint(hint);
                  }}
                  onDragLeave={() => {
                    if (dropHint?.targetId === layer.id) {
                      setDropHint(null);
                    }
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const hint = computeDropTarget(
                      layer,
                      e.clientY,
                      e.currentTarget.getBoundingClientRect(),
                    );
                    handleDropOnTarget(layer, hint);
                    draggedIdsRef.current = [];
                    setDraggedIds([]);
                    setDropHint(null);
                  }}
                  onDragEnd={() => {
                    draggedIdsRef.current = [];
                    setDraggedIds([]);
                    setDropHint(null);
                  }}
                  style={{ paddingLeft: `${4 + layer.depth * 12}px` }}
                  className={`group relative flex items-center gap-1 rounded pr-1.5 py-1 text-xs transition-colors ${
                    hintHere === "inside"
                      ? "bg-primary/25 ring-1 ring-primary"
                      : layer.selected
                        ? "bg-primary/20 text-zinc-100"
                        : isScope
                          ? "bg-zinc-800/60 text-zinc-200"
                          : "text-zinc-300 hover:bg-zinc-800/70"
                  } ${!layer.effectively_visible ? "opacity-45" : ""}`}
                >
                  {hintHere === "before" && (
                    <div className="pointer-events-none absolute top-0 right-1 left-1 h-0.5 bg-primary" />
                  )}
                  {hintHere === "after" && (
                    <div className="pointer-events-none absolute right-1 bottom-0 left-1 h-0.5 bg-primary" />
                  )}

                  {isContainer && layer.has_children ? (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleCollapse(layer.id);
                      }}
                      aria-label={isCollapsed ? `Expand ${layer.name}` : `Collapse ${layer.name}`}
                      className="flex h-4 w-4 shrink-0 items-center justify-center rounded text-zinc-500 hover:text-zinc-200 cursor-pointer"
                    >
                      {isCollapsed ? (
                        <ChevronRight className="size-3" />
                      ) : (
                        <ChevronDown className="size-3" />
                      )}
                    </button>
                  ) : (
                    <span className="h-4 w-4 shrink-0" />
                  )}

                  {layer.kind === "frame" ? (
                    <Frame className="size-3 shrink-0 text-zinc-400" />
                  ) : layer.kind === "group" ? (
                    <Folder className="size-3 shrink-0 text-zinc-400" />
                  ) : (
                    <span
                      className="h-3 w-3 shrink-0 rounded-[2px] border border-white/20"
                      style={{
                        backgroundColor: layer.fill ? rgbaToHex(layer.fill) : "transparent",
                      }}
                    />
                  )}

                  {isEditing ? (
                    <input
                      type="text"
                      autoFocus
                      value={draftName}
                      onChange={(e) => setDraftName(e.target.value)}
                      onBlur={() => commitRename(layer)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") commitRename(layer);
                        if (e.key === "Escape") setEditingLayerId(null);
                      }}
                      className="h-5 min-w-0 flex-1 rounded border border-primary bg-zinc-900 px-1 text-xs text-zinc-100 outline-none"
                    />
                  ) : (
                    <button
                      type="button"
                      onClick={(e) => onSelectLayer(layer.id, e.shiftKey)}
                      onDoubleClick={() => {
                        if (isContainer) {
                          onEnterScope(layer.id);
                        } else {
                          setEditingLayerId(layer.id);
                          setDraftName(layer.name);
                        }
                      }}
                      className="min-w-0 flex-1 truncate text-left cursor-pointer"
                    >
                      {layer.name}
                    </button>
                  )}

                  <div className="flex shrink-0 items-center gap-0.5">
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleLocked(layer.id, !layer.locked);
                      }}
                      aria-label={layer.locked ? `Unlock ${layer.name}` : `Lock ${layer.name}`}
                      title={layer.locked ? "Unlock" : "Lock"}
                      className={`rounded p-0.5 transition-opacity cursor-pointer ${
                        layer.locked
                          ? "text-amber-400 opacity-100"
                          : "text-zinc-500 opacity-0 group-hover:opacity-100 hover:text-zinc-200"
                      }`}
                    >
                      {layer.locked ? <Lock className="size-3" /> : <Unlock className="size-3" />}
                    </button>

                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleVisibility(layer.id, !layer.visible);
                      }}
                      aria-label={layer.visible ? `Hide ${layer.name}` : `Show ${layer.name}`}
                      title={layer.visible ? "Hide" : "Show"}
                      className={`rounded p-0.5 transition-opacity cursor-pointer ${
                        !layer.visible
                          ? "text-zinc-400 opacity-100"
                          : "text-zinc-500 opacity-0 group-hover:opacity-100 hover:text-zinc-200"
                      }`}
                    >
                      {layer.visible ? <Eye className="size-3" /> : <EyeOff className="size-3" />}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
