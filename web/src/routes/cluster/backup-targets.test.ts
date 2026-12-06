import { describe, expect, test } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { ApiError, type Schemas } from "@/api/client"
import { clusterBackupTargetsQuery } from "@/api/queries"
import { BackupTargets } from "@/routes/cluster/backup-targets"
import type {} from "@/router"

/** The summary as it renders once `/cluster/backups/targets` has answered with `answer`. */
async function summary(answer: () => Promise<Schemas.ClusterBackupTargets>): Promise<string> {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } })
  await client
    .query({ ...clusterBackupTargetsQuery, queryFn: answer, retry: false })
    .catch(() => undefined)
  const rootRoute = createRootRoute()
  const route = createRoute({
    getParentRoute: () => rootRoute,
    path: "/cluster/backups",
    component: BackupTargets,
  })
  const router = createRouter({
    routeTree: rootRoute.addChildren([route]),
    history: createMemoryHistory({ initialEntries: ["/cluster/backups"] }),
  })
  await router.load()
  return renderToStaticMarkup(
    createElement(QueryClientProvider, { client }, createElement(RouterProvider, { router })),
  )
}

describe("BackupTargets", () => {
  test("a summary that did not load says so, not that nothing needs a look", async () => {
    const markup = await summary(() =>
      Promise.reject(
        new ApiError(403, {
          type: "/problems/forbidden",
          title: "You do not have permission",
          status: 403,
          detail: "The cluster does not let you list namespaces.",
          fix: "Ask a cluster administrator for access, or use an account that has it.",
          kind: "forbidden",
          summary: {
            key: "problem.summary.forbidden",
            params: { verb: "list", resource: "namespaces" },
          },
          denied: { verb: "list", group: "", resource: "namespaces" },
        }),
      ),
    )
    expect(markup).toMatch(/Backups that need attention/)
    expect(markup).toMatch(/Checking every project&#x27;s backups/)
  })

  test("a summary with nothing to show is hidden", async () => {
    const markup = await summary(() => Promise.resolve({ projects: [], read: 2, unread: [] }))
    expect(markup).not.toMatch(/Backups that need attention/)
  })
})
