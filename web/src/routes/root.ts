import { createRootRoute } from "@tanstack/react-router"

import { AppShell } from "@/components/app-shell"
import { NotFound } from "@/components/not-found"

export const rootRoute = createRootRoute({
  component: AppShell,
  notFoundComponent: NotFound,
})
