import { describe, test, expect } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import { buildsQuery, releasesQuery, serviceTimelineQuery } from "@/api/queries"
import { activityOf, releasesOf } from "@/model/changes"
import type { Event } from "@/model/service"
import { origin, projectBuilds, service } from "@/test/fixtures"
import { DeploymentsTab } from "@/routes/service/deployments"

function emptyTab(
  kind: Schemas.WorkloadKind,
  name: string,
  timeline: Schemas.TimelineEntry[] = [],
  builds?: Schemas.ProjectBuilds,
): string {
  const client = new QueryClient()
  if (builds) client.setQueryData(buildsQuery("shop").queryKey, builds)
  client.setQueryData(releasesQuery("shop", kind, name).queryKey, { items: [] })
  client.setQueryData(serviceTimelineQuery("shop", kind, name).queryKey, {
    id: name,
    items: timeline,
    truncated: false,
    errors: [],
  })
  return renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client },
      createElement(DeploymentsTab, {
        project: "shop",
        service: service({ kind, name }),
        events: [],
        onTab: () => {},
      }),
    ),
  )
}

describe("An empty Deployments tab", () => {
  test("says where a Deployment's deployments will show, never that it has none", () => {
    const html = emptyTab("Deployment", "worker")
    expect(html).toMatch(/a new deployment shows up here\./)
    expect(html).not.toMatch(/No deployments/)
    expect(html).not.toMatch(/Jobs and CronJobs/)
  })

  test("says Jobs and CronJobs keep no deployment history", () => {
    expect(emptyTab("CronJob", "nightly")).toMatch(
      /Jobs and CronJobs don&#x27;t keep deployment history\./,
    )
  })

  test("warns when the run list could not be read even without any rows", () => {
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
    const html = emptyTab("Deployment", "worker", [], builds)
    expect(html).toContain("Couldn&#x27;t read some objects")
    expect(html).not.toContain("a new deployment shows up here")
  })

  test("still shows the service's recent warnings", () => {
    const html = emptyTab("CronJob", "nightly", [entry("warning", "2026-10-04T00:00:00Z")])
    expect(html).toMatch(/Recent events/)
    expect(html).not.toMatch(/No recent warnings/)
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

const event = (type: string, lastSeen: string, id: string): Event => ({
  id,
  type,
  lastSeenAt: lastSeen,
  reason: "BackOff",
  note: "",
  count: 1,
  origin: origin("Event", id),
})

const entry = (kind: Schemas.EntryKind, at: string, revision?: number): Schemas.TimelineEntry => ({
  at,
  kind,
  workload: { kind: "Deployment", name: "api" },
  message: { key: `timeline.${kind}` },
  release: revision ? { revision, name: `api-${revision}`, images: [], current: false } : null,
})

describe("A service's releases", () => {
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

const kinds = (activity: ReturnType<typeof activityOf>) =>
  activity.map((h) => (h.kind === "warning" ? h.event.id : h.entry.kind))

describe("A service's recent activity", () => {
  test("is the warning events the cluster still holds, newest first, without a timeline", () => {
    const activity = activityOf([
      event("Warning", "2026-10-02T00:00:00Z", "early"),
      event("Normal", "2026-10-04T00:00:00Z", "n"),
      event("Warning", "2026-10-04T00:00:00Z", "late"),
    ])
    expect(kinds(activity)).toStrictEqual(["late", "early"])
  })

  test("takes the timeline over events and leaves its releases to the release rows", () => {
    const activity = activityOf(
      [event("Warning", "2026-10-04T00:00:00Z", "w")],
      [
        entry("write", "2026-10-02T00:00:00Z"),
        entry("release", "2026-10-03T00:00:00Z", 2),
        entry("warning", "2026-10-04T00:00:00Z"),
      ],
    )
    expect(kinds(activity)).toStrictEqual(["warning", "write"])
  })
})
