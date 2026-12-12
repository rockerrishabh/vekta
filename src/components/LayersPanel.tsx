import {
  ChevronLeft,
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  Folder,
  Frame,
  Layers,
  Lock,
  Search,
  Unlock,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";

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
  onCollapse: () => void;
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
  onCollapse,
}: LayersPanelProps) {
  const [collapsedIds, setCollapsedIds] = useState<Set<string>>(() => new Set());
  const [editingLayerId, setEditingLayerId] = useState<string | null>(null);
  const [draftName, setDraftName] = useState<string>("");
  const [searchQuery, setSearchQuery] = useState("");
  const [draggedIds, setDraggedIds] = useState<string[]>([]);
  const draggedIdsRef = useRef<string[]>([]);
  const [dropHint, setDropHint] = useState<DropHint | null>(null);
  const [activeLayerId, setActiveLayerId] = useState<string | null>(null);

  const lastFocusedLayerRef = useRef<{
    id: string;
    parentId: string | null;
    indexInParent: number;
  } | null>(null);

  const layersById = useMemo(() => {
    const map = new Map<string, LayerItemView>();
    for (const layer of layers) {
      map.set(layer.id, layer);
    }
    return map;
  }, [layers]);

  // Focus restoration: if the focused row was deleted, move focus to the
  // nearest surviving sibling (or parent, or first row) instead of body.
  useEffect(() => {
    const last = lastFocusedLayerRef.current;
    if (!last || layersById.has(last.id)) return;
    const active = document.activeElement;
    if (active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement) return;
    const siblings = layers
      .filter((layer) => layer.parent_id === last.parentId)
      .sort((a, b) => a.index_in_parent - b.index_in_parent);
    const target =
      siblings[Math.min(last.indexInParent, siblings.length - 1)] ??
      (last.parentId ? layersById.get(last.parentId) : undefined) ??
      layers[0];
    if (!target) return;
    setActiveLayerId(target.id);
    requestAnimationFrame(() => {
      document.getElementById(`layer-row-${target.id}`)?.focus();
    });
  }, [layers, layersById]);

  // Reveal: ancestors of the first selected layer are treated as
  // expanded (derived during render) and scrolled into view without
  // stealing focus. User toggles write through via revealOverrides,
  // keyed to the selection they were made against.
  const revealState = useMemo(() => {
    const first = selection[0];
    if (!first || !layersById.has(first)) {
      return { first: "", ancestors: new Set<string>() };
    }
    const ancestors = new Set<string>();
    let cur = layersById.get(first)?.parent_id;
    const visited = new Set<string>([first]);
    while (cur && !visited.has(cur)) {
      visited.add(cur);
      ancestors.add(cur);
      cur = layersById.get(cur)?.parent_id;
    }
    return { first, ancestors };
  }, [selection, layersById]);
  const [revealOverrides, setRevealOverrides] = useState<{
    forId: string;
    ids: Set<string>;
  }>({ forId: "", ids: new Set() });
  const effectiveCollapsedIds = useMemo(() => {
    const next = new Set(collapsedIds);
    for (const id of revealState.ancestors) next.delete(id);
    if (revealOverrides.forId === revealState.first) {
      for (const id of revealOverrides.ids) next.add(id);
    }
    return next;
  }, [collapsedIds, revealState, revealOverrides]);

  useEffect(() => {
    const first = selection[0];
    if (!first) return;
    requestAnimationFrame(() => {
      document.getElementById(`layer-row-${first}`)?.scrollIntoView({ block: "nearest" });
    });
  }, [selection]);

  const selectionAnnouncement = useMemo(() => {
    if (selection.length === 0) return "";
    const names = selection
      .map((id) => layersById.get(id)?.name)
      .filter((name): name is string => Boolean(name));
    return names.length > 0 ? `${names.join(", ")} selected` : "";
  }, [selection, layersById]);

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
      if (isContainer && layer.has_children && effectiveCollapsedIds.has(layer.id)) {
        hiddenBelowDepth = layer.depth;
      }
    }
    return out;
  }, [effectiveCollapsedIds, layers]);

  const filteredRows = useMemo(() => {
    const query = searchQuery.trim().toLocaleLowerCase();
    if (!query) return visibleRows;
    const includedIds = new Set<string>();
    for (const layer of layers) {
      if (!layer.name.toLocaleLowerCase().includes(query)) continue;
      let current: LayerItemView | undefined = layer;
      while (current && !includedIds.has(current.id)) {
        includedIds.add(current.id);
        current = current.parent_id ? layersById.get(current.parent_id) : undefined;
      }
    }
    return layers.filter((layer) => includedIds.has(layer.id));
  }, [layers, layersById, searchQuery, visibleRows]);

  const focusedLayerId = filteredRows.some((layer) => layer.id === activeLayerId)
    ? activeLayerId
    : (filteredRows[0]?.id ?? null);

  useEffect(() => {
    const clearDragState = () => {
      draggedIdsRef.current = [];
      setDraggedIds([]);
      setDropHint(null);
    };
    window.addEventListener("blur", clearDragState);
    return () => window.removeEventListener("blur", clearDragState);
  }, []);

  const toggleCollapse = (id: string) => {
    if (effectiveCollapsedIds.has(id)) {
      setCollapsedIds((prev) => {
        if (!prev.has(id)) return prev;
        const next = new Set(prev);
        next.delete(id);
        return next;
      });
      setRevealOverrides((prev) => {
        if (prev.forId !== revealState.first || !prev.ids.has(id)) return prev;
        const ids = new Set(prev.ids);
        ids.delete(id);
        return { forId: prev.forId, ids };
      });
    } else if (revealState.ancestors.has(id)) {
      setRevealOverrides((prev) => {
        const ids = prev.forId === revealState.first ? new Set(prev.ids) : new Set<string>();
        ids.add(id);
        return { forId: revealState.first, ids };
      });
    } else {
      setCollapsedIds((prev) => {
        if (prev.has(id)) return prev;
        const next = new Set(prev);
        next.add(id);
        return next;
      });
    }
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

  const handleLayerKeyDown = (
    event: React.KeyboardEvent<HTMLDivElement>,
    layer: LayerItemView,
    rowIndex: number,
  ) => {
    const target = event.target;
    const onLayerLabel = target instanceof HTMLElement && target.hasAttribute("data-layer-label");
    if (target !== event.currentTarget && !onLayerLabel) return;

    if (event.ctrlKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      if (layer.effectively_locked) return;
      const siblingCount = layers.filter((item) => item.parent_id === layer.parent_id).length;
      const nextIndex = layer.index_in_parent + (event.key === "ArrowUp" ? 1 : -1);
      if (nextIndex >= 0 && nextIndex < siblingCount) {
        onReparent([layer.id], layer.parent_id || activePageId, nextIndex);
      }
      return;
    }

    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const nextRow = filteredRows[rowIndex + (event.key === "ArrowDown" ? 1 : -1)];
      if (nextRow) {
        setActiveLayerId(nextRow.id);
        document.getElementById(`layer-row-${nextRow.id}`)?.focus();
      }
      return;
    }

    if (event.key === "ArrowRight" && (layer.kind === "frame" || layer.kind === "group")) {
      event.preventDefault();
      if (effectiveCollapsedIds.has(layer.id)) {
        toggleCollapse(layer.id);
      } else {
        const child = filteredRows[rowIndex + 1];
        if (child?.depth > layer.depth) {
          setActiveLayerId(child.id);
          document.getElementById(`layer-row-${child.id}`)?.focus();
        }
      }
      return;
    }

    if (event.key === "ArrowLeft") {
      if (
        (layer.kind === "frame" || layer.kind === "group") &&
        layer.has_children &&
        !effectiveCollapsedIds.has(layer.id)
      ) {
        event.preventDefault();
        toggleCollapse(layer.id);
      } else if (layer.parent_id) {
        const parent = layersById.get(layer.parent_id);
        if (parent) {
          event.preventDefault();
          setActiveLayerId(parent.id);
          document.getElementById(`layer-row-${parent.id}`)?.focus();
        }
      }
      return;
    }

    if (target === event.currentTarget && (event.key === "Enter" || event.key === " ")) {
      event.preventDefault();
      onSelectLayer(layer.id, event.shiftKey);
      return;
    }

    if (event.key === "F2" && !layer.effectively_locked) {
      event.preventDefault();
      setEditingLayerId(layer.id);
      setDraftName(layer.name);
    }
  };

  const scopeLayer = layersById.get(editingScopeId);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex h-8 shrink-0 items-center justify-between border-b border-border px-2 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
        <span className="flex items-center gap-1.5">
          <Layers className="size-3.5" />
          Layers
        </span>
        <span className="flex items-center gap-1">
          {layers.length}
          <button
            type="button"
            aria-label="Collapse Layers panel"
            title="Collapse Layers panel"
            onClick={onCollapse}
            className="rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
          >
            <ChevronLeft aria-hidden="true" className="size-3.5" />
          </button>
        </span>
      </div>

      <div
        data-testid="layers-drop-area"
        className="flex-1 overflow-y-auto p-1.5"
        onDragOver={(e) => {
          const activeIds = draggedIdsRef.current.length > 0 ? draggedIdsRef.current : draggedIds;
          if (activeIds.length > 0) {
            e.preventDefault();
            if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
          }
        }}
        onDrop={(e) => {
          const activeIds = draggedIdsRef.current.length > 0 ? draggedIdsRef.current : draggedIds;
          if (activeIds.length === 0) return;

          e.preventDefault();
          const directTarget =
            e.target instanceof Element ? e.target.closest<HTMLElement>("[data-layer-id]") : null;
          let targetRow =
            directTarget && e.currentTarget.contains(directTarget) ? directTarget : null;

          if (!targetRow) {
            let nearestDistance = Number.POSITIVE_INFINITY;
            for (const row of e.currentTarget.querySelectorAll<HTMLElement>("[data-layer-id]")) {
              const rect = row.getBoundingClientRect();
              const distance =
                e.clientY < rect.top
                  ? rect.top - e.clientY
                  : e.clientY > rect.bottom
                    ? e.clientY - rect.bottom
                    : 0;
              if (distance < nearestDistance) {
                nearestDistance = distance;
                targetRow = row;
              }
            }
          }

          const targetId = targetRow?.dataset.layerId;
          const target = targetId ? layersById.get(targetId) : undefined;
          if (target && targetRow) {
            const hint = computeDropTarget(target, e.clientY, targetRow.getBoundingClientRect());
            handleDropOnTarget(target, hint);
          } else if (layers.length === 0) {
            onReparent(activeIds, activePageId, 0);
          }

          draggedIdsRef.current = [];
          setDraggedIds([]);
          setDropHint(null);
        }}
      >
        <div className="mb-1 flex items-center justify-between rounded px-2 py-1 text-[11px] font-medium text-muted-foreground">
          <span className="truncate">{pageName}</span>
          {scopeLayer && (
            <span className="ml-1 truncate rounded bg-secondary px-1.5 py-0.5 text-[9px] text-primary">
              In {scopeLayer.name}
            </span>
          )}
        </div>

        <label className="relative mb-1 block">
          <Search
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
          />
          <input
            type="search"
            aria-label="Search layers"
            placeholder="Search layers"
            value={searchQuery}
            onChange={(event) => setSearchQuery(event.target.value)}
            className="h-7 w-full rounded border border-input bg-background pl-7 pr-2 text-xs text-foreground placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
          />
        </label>

        <div aria-live="polite" className="sr-only">
          {selectionAnnouncement}
        </div>

        {layers.length === 0 ? (
          <div className="px-2 py-3 text-[11px] text-muted-foreground">
            No shapes yet. Press <kbd className="rounded bg-secondary px-1">R</kbd> or{" "}
            <kbd className="rounded bg-secondary px-1">F</kbd> to draw on {pageName}.
          </div>
        ) : (
          <div role="tree" aria-label="Layers" className="space-y-0.5">
            {filteredRows.map((layer, rowIndex) => {
              const isContainer = layer.kind === "frame" || layer.kind === "group";
              const isCollapsed = effectiveCollapsedIds.has(layer.id);
              const isEditing = editingLayerId === layer.id;
              const isScope = layer.id === editingScopeId;
              const hintHere = dropHint?.targetId === layer.id ? dropHint.position : null;

              return (
                <div
                  key={layer.id}
                  id={`layer-row-${layer.id}`}
                  role="treeitem"
                  aria-label={`${layer.name}, ${layer.kind}${hintHere ? `, drop ${hintHere}` : ""}`}
                  aria-level={layer.depth + 1}
                  aria-selected={selection.includes(layer.id)}
                  aria-expanded={
                    isContainer && layer.has_children
                      ? searchQuery.trim()
                        ? filteredRows.some(
                            (row) => row.depth > layer.depth && row.parent_id === layer.id,
                          )
                        : !isCollapsed
                      : undefined
                  }
                  tabIndex={focusedLayerId === layer.id ? 0 : -1}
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
                  onFocus={() => {
                    setActiveLayerId(layer.id);
                    lastFocusedLayerRef.current = {
                      id: layer.id,
                      parentId: layer.parent_id,
                      indexInParent: layer.index_in_parent,
                    };
                  }}
                  onKeyDown={(event) => handleLayerKeyDown(event, layer, rowIndex)}
                  style={{ paddingLeft: `${4 + layer.depth * 12}px` }}
                  className={`group relative flex items-center gap-1 rounded pr-1.5 py-1 text-xs transition-colors ${
                    hintHere === "inside"
                      ? "bg-primary/25 ring-1 ring-primary"
                      : layer.selected
                        ? "bg-primary/20 text-foreground"
                        : isScope
                          ? "bg-accent/60 text-foreground"
                          : "text-muted-foreground hover:bg-accent/70"
                  } ${!layer.effectively_visible ? "opacity-45" : ""} focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring`}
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
                      className="flex h-4 w-4 shrink-0 items-center justify-center rounded text-muted-foreground hover:text-foreground cursor-pointer"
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
                    <Frame className="size-3 shrink-0 text-muted-foreground" />
                  ) : layer.kind === "group" ? (
                    <Folder className="size-3 shrink-0 text-muted-foreground" />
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
                      className="h-5 min-w-0 flex-1 rounded border border-primary bg-background px-1 text-xs text-foreground outline-none"
                    />
                  ) : (
                    <button
                      type="button"
                      data-layer-label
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
                          ? "text-warning opacity-100"
                          : "text-muted-foreground opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 hover:text-foreground"
                      } focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring`}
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
                          ? "text-muted-foreground opacity-100"
                          : "text-muted-foreground opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 hover:text-foreground"
                      } focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring`}
                    >
                      {layer.visible ? <Eye className="size-3" /> : <EyeOff className="size-3" />}
                    </button>
                  </div>
                </div>
              );
            })}
            {filteredRows.length === 0 && (
              <p className="px-2 py-3 text-xs text-muted-foreground">
                No layers match this search.
              </p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
