import { Frame, Hand, MousePointer2, Square } from "lucide-react";

import type { CanvasTool } from "@/components/EditorCanvas";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

interface ToolDockItem {
  id: CanvasTool;
  label: string;
  shortcut: string;
  hint: string;
  Icon: typeof MousePointer2;
}

const TOOL_ITEMS: ToolDockItem[] = [
  { id: "select", label: "Select Tool", shortcut: "V", hint: "Move / Select", Icon: MousePointer2 },
  { id: "hand", label: "Hand Tool", shortcut: "H", hint: "Hand / Pan", Icon: Hand },
  { id: "frame", label: "Frame Tool", shortcut: "F", hint: "Frame", Icon: Frame },
  { id: "rectangle", label: "Rectangle Tool", shortcut: "R", hint: "Rectangle", Icon: Square },
];

/**
 * Floating bottom-centered tool dock. Only tools that are actually
 * implemented are listed; new tool families append items here as
 * their engine support lands (shapes, pen, text).
 */
export function ToolDock({
  tool,
  onSelectTool,
}: {
  tool: CanvasTool;
  onSelectTool: (tool: CanvasTool) => void;
}) {
  return (
    <div
      role="toolbar"
      aria-label="Canvas tools"
      className="absolute bottom-3 left-1/2 z-20 -translate-x-1/2"
    >
      <div className="flex items-center gap-1 rounded-full border border-border bg-card/95 p-1 shadow-lg">
        {TOOL_ITEMS.map((item) => (
          <Tooltip key={item.id}>
            <TooltipTrigger asChild>
              <Button
                variant={tool === item.id ? "activeTool" : "ghost"}
                size="icon"
                onClick={() => onSelectTool(item.id)}
                aria-label={item.label}
                aria-pressed={tool === item.id}
              >
                <item.Icon />
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              {item.hint} ({item.shortcut})
            </TooltipContent>
          </Tooltip>
        ))}
      </div>
    </div>
  );
}
