import { Copy, FileText, Plus, X } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import type { PageSummaryView } from "@/generated/editor-view";

interface PageBarProps {
  pages: PageSummaryView[];
  activePageId: string;
  onSwitchPage: (pageId: string) => void;
  onCreatePage: () => void;
  onRenamePage: (pageId: string, name: string) => void;
  onDuplicatePage: (pageId: string) => void;
  onDeletePage: (pageId: string) => void;
  onReorderPage: (pageId: string, newIndex: number) => void;
}

export function PageBar({
  pages,
  activePageId,
  onSwitchPage,
  onCreatePage,
  onRenamePage,
  onDuplicatePage,
  onDeletePage,
  onReorderPage,
}: PageBarProps) {
  const [editingPageId, setEditingPageId] = useState<string | null>(null);
  const [draftName, setDraftName] = useState<string>("");
  const [draggedPageId, setDraggedPageId] = useState<string | null>(null);
  const [dropIndex, setDropIndex] = useState<number | null>(null);
  const [menu, setMenu] = useState<{
    pageId: string;
    pageName: string;
    x: number;
    y: number;
  } | null>(null);

  const commitRename = (page: PageSummaryView) => {
    const trimmed = draftName.trim();
    setEditingPageId(null);
    if (trimmed && trimmed !== page.name) {
      onRenamePage(page.id, trimmed);
    }
  };

  return (
    <div className="border-b border-border bg-card">
      <div className="flex h-7 items-center justify-between px-3 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
        <span>Pages ({pages.length})</span>
        <Button
          variant="ghost"
          size="icon"
          className="h-5 w-5 text-muted-foreground hover:text-foreground"
          onClick={onCreatePage}
          title="Add Page"
          aria-label="Add Page"
        >
          <Plus className="size-3.5" />
        </Button>
      </div>

      <div
        className="max-h-28 space-y-0.5 overflow-y-auto px-1.5 pb-1.5"
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          const rows = [...e.currentTarget.querySelectorAll<HTMLElement>("[data-page-id]")];
          const current = rows.findIndex((row) => row.contains(document.activeElement));
          if (current < 0) return;
          e.preventDefault();
          const next =
            e.key === "ArrowDown"
              ? Math.min(rows.length - 1, current + 1)
              : Math.max(0, current - 1);
          rows[next]?.querySelector<HTMLButtonElement>("button")?.focus();
        }}
      >
        {pages.map((page, idx) => {
          const isActive = page.id === activePageId;
          const isEditing = editingPageId === page.id;
          const isDropTarget = dropIndex === idx && draggedPageId !== page.id;

          return (
            <div
              key={page.id}
              data-page-id={page.id}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({
                  pageId: page.id,
                  pageName: page.name,
                  x: Math.min(e.clientX, window.innerWidth - 180),
                  y: Math.min(e.clientY, window.innerHeight - 140),
                });
              }}
              draggable={!isEditing}
              onDragStart={(e) => {
                setDraggedPageId(page.id);
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("text/vekta-page", page.id);
              }}
              onDragOver={(e) => {
                if (!draggedPageId) return;
                e.preventDefault();
                e.dataTransfer.dropEffect = "move";
                setDropIndex(idx);
              }}
              onDragLeave={() => {
                if (dropIndex === idx) setDropIndex(null);
              }}
              onDrop={(e) => {
                e.preventDefault();
                const sourceId = draggedPageId;
                setDraggedPageId(null);
                setDropIndex(null);
                if (sourceId && sourceId !== page.id) {
                  onReorderPage(sourceId, idx);
                }
              }}
              onDragEnd={() => {
                setDraggedPageId(null);
                setDropIndex(null);
              }}
              className={`group flex items-center gap-1.5 rounded px-2 py-1 text-xs transition-colors ${
                isDropTarget ? "ring-1 ring-primary" : ""
              } ${
                isActive
                  ? "bg-primary/20 font-medium text-foreground"
                  : "text-muted-foreground hover:bg-accent hover:text-foreground"
              }`}
            >
              <FileText className="size-3 shrink-0 text-muted-foreground" />
              {isEditing ? (
                <input
                  type="text"
                  autoFocus
                  value={draftName}
                  onChange={(e) => setDraftName(e.target.value)}
                  onBlur={() => commitRename(page)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") commitRename(page);
                    if (e.key === "Escape") setEditingPageId(null);
                  }}
                  className="h-5 min-w-0 flex-1 rounded border border-primary bg-background px-1 text-xs text-foreground outline-none"
                />
              ) : (
                <button
                  type="button"
                  onClick={() => onSwitchPage(page.id)}
                  onDoubleClick={() => {
                    setEditingPageId(page.id);
                    setDraftName(page.name);
                  }}
                  title="Click to switch page; double-click to rename"
                  className="min-w-0 flex-1 truncate text-left cursor-pointer"
                >
                  {page.name}
                </button>
              )}

              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onDuplicatePage(page.id);
                }}
                aria-label={`Duplicate ${page.name}`}
                title={`Duplicate ${page.name}`}
                className="rounded p-0.5 opacity-0 transition-opacity hover:text-foreground focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring group-hover:opacity-100 cursor-pointer"
              >
                <Copy className="size-3" />
              </button>

              <button
                type="button"
                disabled={pages.length <= 1}
                onClick={(e) => {
                  e.stopPropagation();
                  onDeletePage(page.id);
                  // Restoration: focus the surviving page at the same
                  // index (or the last one) once the row is removed.
                  requestAnimationFrame(() => {
                    const rows = document.querySelectorAll("[data-page-id]");
                    const target =
                      rows[Math.min(idx, rows.length - 1)]?.querySelector<HTMLButtonElement>(
                        "button",
                      );
                    target?.focus();
                  });
                }}
                aria-label={`Delete ${page.name}`}
                title={
                  pages.length <= 1
                    ? "Cannot delete the last remaining page"
                    : `Delete ${page.name}`
                }
                className={`rounded p-0.5 transition-opacity focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring ${
                  pages.length <= 1
                    ? "opacity-20 cursor-not-allowed text-muted-foreground/60"
                    : "opacity-0 group-hover:opacity-100 text-muted-foreground hover:text-destructive cursor-pointer"
                }`}
              >
                <X className="size-3" />
              </button>
            </div>
          );
        })}
      </div>

      {menu && (
        <>
          <button
            type="button"
            aria-hidden="true"
            tabIndex={-1}
            className="fixed inset-0 z-40 cursor-default"
            onClick={() => setMenu(null)}
          />
          <div
            role="menu"
            aria-label={`Page actions for ${menu.pageName}`}
            ref={(el) => {
              el?.querySelector<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')?.focus();
            }}
            className="fixed z-50 min-w-44 rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-lg"
            style={{ left: menu.x, top: menu.y }}
            onKeyDown={(e) => {
              if (e.key === "Escape") setMenu(null);
            }}
          >
            <button
              type="button"
              role="menuitem"
              className="w-full rounded px-2 py-1.5 text-left text-xs hover:bg-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring cursor-pointer"
              onClick={() => {
                const target = menu;
                setMenu(null);
                setEditingPageId(target.pageId);
                setDraftName(target.pageName);
              }}
            >
              Rename
            </button>
            <button
              type="button"
              role="menuitem"
              className="w-full rounded px-2 py-1.5 text-left text-xs hover:bg-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring cursor-pointer"
              onClick={() => {
                const target = menu;
                setMenu(null);
                onDuplicatePage(target.pageId);
              }}
            >
              Duplicate Page
            </button>
            <button
              type="button"
              role="menuitem"
              disabled={pages.length <= 1}
              className="w-full rounded px-2 py-1.5 text-left text-xs hover:bg-accent disabled:pointer-events-none disabled:opacity-45 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring cursor-pointer"
              onClick={() => {
                const target = menu;
                setMenu(null);
                onDeletePage(target.pageId);
              }}
            >
              Delete Page
            </button>
          </div>
        </>
      )}
    </div>
  );
}
