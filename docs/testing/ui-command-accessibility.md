# Editor commands and Layers accessibility

The File, Edit, View, and Object menus, global keyboard shortcuts, and canvas object context menu dispatch through the same editor action handler. Menu navigation supports Arrow keys, Home, End, and Escape; global shortcuts yield while a menu, context menu, or modal dialog owns keyboard input.

The Layers panel provides name search, a labelled tree with hierarchy levels and expanded/selected state, Arrow-key navigation, F2 rename, and Ctrl+ArrowUp/Down sibling reordering. Lock and visibility controls become visible on keyboard focus. Both sidebars can be collapsed and restored without changing their preferred widths. Resize gestures stop on pointer cancellation, lost capture, or window blur; native layer drags are cleared on drag end or window blur.

## Verification

- `pnpm exec playwright test tests/ui/editor-workflows.spec.ts` verifies shared command dispatch, menu keyboard ownership, context actions, layer search and keyboard reordering, and collapse/restore while drawing and retaining undo state.
- The same browser suite covers pointer alignment during panel resizing.

Keyboard workflows with Windows Narrator, native WebView2 layer dragging after the UI changes, and physical-mouse behavior still require manual Windows qualification. Passing Chromium automation does not close those gates.
