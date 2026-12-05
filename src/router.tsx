import {
  createHashHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
} from "@tanstack/react-router";

import { EditorShell } from "@/components/EditorShell";

const rootRoute = createRootRoute({
  component: () => <Outlet />,
});

const editorRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  component: EditorShell,
});

const routeTree = rootRoute.addChildren([editorRoute]);

export const router = createRouter({
  routeTree,
  history: createHashHistory(),
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}
