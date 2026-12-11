import { FileText, Plus, X } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import type { PageSummaryView } from "@/generated/editor-view";

interface PageBarProps {
  pages: PageSummaryView[];
  activePageId: string;
  onSwitchPage: (pageId: string) => void;
  onCreatePage: () => void;
  onRenamePage: (pageId: string, name: string) => void;
  onDeletePage: (pageId: string) => void;
  onReorderPage: (pageId: string, newIndex: number) => void;
}

export function PageBar({
  pages,
  activePageId,
  onSwitchPage,
  onCreatePage,
  onRenamePage,
  onDeletePage,
  onReorderPage,
}: PageBarProps) {
  const [editingPageId, setEditingPageId] = useState<string | null>(null);
  const [draftName, setDraftName] = useState<string>("");
  const [draggedPageId, setDraggedPageId] = useState<string | null>(null);
  const [dropIndex, setDropIndex] = useState<number | null>(null);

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
    </div>
  );
}
