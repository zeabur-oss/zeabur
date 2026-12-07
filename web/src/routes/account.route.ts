import { createRoute, redirect } from "@tanstack/react-router"
import { rootRoute } from "@/routes/root"

/** The account page is part of the settings page now. */
export const route = createRoute({
  getParentRoute: () => rootRoute,
  path: "/account",
  beforeLoad: ({ location }) => {
    throw redirect({ to: "/settings", hash: location.hash, replace: true })
  },
})
