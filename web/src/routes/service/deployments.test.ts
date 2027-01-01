import { describe, test, expect } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import {
  createMemoryHistory,
  createRouter,
  createRootRoute,
  RouterProvider,
} from "@tanstack/react-router"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import { buildsQuery, releasesQuery, serviceTimelineQuery } from "@/api/queries/deployments"
import { releasesOf } from "@/model/changes"
import { projectBuilds, service } from "@/test/fixtures"
import { DeploymentsTab } from "@/routes/service/deployments"

async function deploymentsTab(
  kind: Schemas.WorkloadKind,
  name: string,
  items: Schemas.WorkloadRelease[] = [],
  builds?: Schemas.ProjectBuilds,
): Promise<string> {
  const client = new QueryClient()
  if (builds) client.setQueryData(buildsQuery("shop").queryKey, builds)
  client.setQueryData(releasesQuery("shop", kind, name).queryKey, { items })
  client.setQueryData(serviceTimelineQuery("shop", kind, name).queryKey, {
    id: name,
    items: [],
    truncated: false,
    errors: [],
  })
  const router = createRouter({
    routeTree: createRootRoute({
      component: () =>
        createElement(DeploymentsTab, {
          project: "shop",
          service: service({ kind, name }),
          onTab: () => {},
        }),
    }),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  })
  await router.load()
  return renderToStaticMarkup(
    createElement(QueryClientProvider, { client }, createElement(RouterProvider, { router })),
  )
}

describe("An empty Deployments tab", () => {
  test("says where a Deployment's deployments will show, never that it has none", async () => {
    const html = await deploymentsTab("Deployment", "worker")
    expect(html).toMatch(/a new deployment shows up here\./)
    expect(html).not.toMatch(/No deployments/)
    expect(html).not.toMatch(/Jobs and CronJobs/)
  })

  test("says Jobs and CronJobs keep no deployment history", async () => {
    expect(await deploymentsTab("CronJob", "nightly")).toMatch(
      /Jobs and CronJobs don&#x27;t keep deployment history\./,
    )
  })

  test("warns when the run list could not be read even without any rows", async () => {
    const builds = projectBuilds({
      error: undefined,
      runs: {
        error: {
          code: 422,
          reason: "Invalid",
          message: "invalid history",
          details: { kind: "buildruns", group: "builder.zeabur.com" },
        },
      },
    })
    const html = await deploymentsTab("Deployment", "worker", [], builds)
    expect(html).toContain("Couldn&#x27;t read some objects")
    expect(html).not.toContain("a new deployment shows up here")
  })
})

const release = (revision: number, created: string): Schemas.WorkloadRelease => ({
  name: `api-${revision}`,
  revision,
  createdAt: created,
  current: false,
  images: [],
  pods: { ready: 0, total: 0 },
  template: {},
  templateYaml: "",
})

const entry = (kind: Schemas.EntryKind, at: string, revision?: number): Schemas.TimelineEntry => ({
  at,
  kind,
  workload: { kind: "Deployment", name: "api" },
  message: { key: `timeline.${kind}` },
  release: revision ? { revision, name: `api-${revision}`, images: [], current: false } : null,
})

describe("A service's releases", () => {
  test("only real versions offer comparison and rollback", async () => {
    const tab = (placeholder: boolean) =>
      deploymentsTab("Deployment", "api", [
        { ...release(2, "2026-10-03T00:00:00Z"), current: true },
        { ...release(1, "2026-10-01T00:00:00Z"), changeCause: "First template", placeholder },
      ])
    const previous = await tab(false)
    const pending = await tab(true)
    expect(pending).toContain("First template")
    for (const action of ["Compare", "Roll back to this version"]) {
      expect(previous).toContain(action)
      expect(pending).not.toContain(action)
    }
  })

  test("are one row per release, the running one first, joined to the timeline by revision", () => {
    const rows = releasesOf(
      [
        release(3, "2026-10-05T00:00:00Z"),
        { ...release(2, "2026-10-03T00:00:00Z"), current: true },
        release(1, "2026-10-01T00:00:00Z"),
      ],
      [entry("release", "2026-10-03T00:00:00Z", 2), entry("warning", "2026-10-04T00:00:00Z")],
    )
    expect(rows.map((r) => r.release.revision)).toStrictEqual([2, 3, 1])
    expect(rows.map((r) => r.entry?.kind)).toStrictEqual(["release", undefined, undefined])
  })
})
