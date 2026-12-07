import { describe, test, expect } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import { releasesQuery, serviceTimelineQuery } from "@/api/queries"
import { historyOf } from "@/model/changes"
import type { Event } from "@/model/service"
import { origin, service } from "@/test/fixtures"
import { DeploymentsTab } from "@/routes/service/deployments"

function emptyTab(kind: Schemas.WorkloadKind, name: string): string {
  const client = new QueryClient()
  client.setQueryData(releasesQuery("shop", kind, name).queryKey, { items: [] })
  client.setQueryData(serviceTimelineQuery("shop", kind, name).queryKey, {
    id: name,
    items: [],
    truncated: false,
    unreadable: [],
  })
  return renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client },
      createElement(DeploymentsTab, {
        project: "shop",
        service: service({ kind, name }),
        events: [],
        onEvents: () => {},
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

  test("says Jobs and CronJobs keep no releases", () => {
    expect(emptyTab("CronJob", "nightly")).toMatch(/Jobs and CronJobs keep no releases\./)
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

const revisions = (rows: ReturnType<typeof historyOf>) => rows.map((r) => r.release.revision)
const happened = (rows: ReturnType<typeof historyOf>) =>
  rows.map((r) => r.happened.map((h) => (h.kind === "warning" ? h.event.id : h.entry.kind)))

describe("A service's history", () => {
  const two = [release(1, "2026-10-01T00:00:00Z"), release(2, "2026-10-03T00:00:00Z")]

  test("is one row per release, the running one first, and no event is a release", () => {
    const rows = historyOf(
      [
        release(3, "2026-10-05T00:00:00Z"),
        { ...release(2, "2026-10-03T00:00:00Z"), current: true },
        release(1, "2026-10-01T00:00:00Z"),
      ],
      [event("Warning", "2026-10-04T00:00:00Z", "w")],
    )
    expect(revisions(rows)).toStrictEqual([2, 3, 1])
  })

  test("lists under the running release only what happened since it started, warnings only", () => {
    const rows = historyOf(two, [
      event("Warning", "2026-10-02T00:00:00Z", "early"),
      event("Warning", "2026-10-04T00:00:00Z", "late"),
      event("Normal", "2026-10-04T00:00:00Z", "n"),
      event("Warning", "2026-09-01T00:00:00Z", "before"),
    ])
    expect(happened(rows)).toStrictEqual([["late"], []])
  })

  test("takes the timeline over events, joining releases by revision for who started them", () => {
    const rows = historyOf(
      two,
      [event("Warning", "2026-10-04T00:00:00Z", "w")],
      [
        entry("warning", "2026-10-04T00:00:00Z"),
        entry("release", "2026-10-03T00:00:00Z", 2),
        entry("write", "2026-10-02T00:00:00Z"),
      ],
    )
    expect(rows[0]?.entry?.kind).toBe("release")
    expect(happened(rows)).toStrictEqual([["warning"], []])
  })

  test("lists nothing under a rollback's release, whose start is not known", () => {
    // #3 reuses #1's ReplicaSet, so it keeps #1's creation time; when it started is not known.
    const rows = historyOf(
      [
        { ...release(3, "2026-10-01T00:00:00Z"), current: true },
        release(2, "2026-10-03T00:00:00Z"),
        release(1, "2026-09-01T00:00:00Z"),
      ],
      [
        event("Warning", "2026-10-05T00:00:00Z", "unsure"),
        event("Warning", "2026-09-15T00:00:00Z", "early"),
      ],
    )
    expect(revisions(rows)).toStrictEqual([3, 2, 1])
    expect(happened(rows)).toStrictEqual([[], [], []])
    expect(rows.map((r) => r.unsure ?? false)).toStrictEqual([true, false, false])
  })

  test("keeps what happened when two releases started at the same time", () => {
    const at = "2026-10-03T00:00:00Z"
    const rows = historyOf(
      [release(1, at), { ...release(2, at), current: true }],
      [event("Warning", "2026-10-04T00:00:00Z", "w")],
    )
    expect(happened(rows)).toStrictEqual([["w"], []])
    expect(rows.map((r) => r.unsure ?? false)).toStrictEqual([false, false])
  })
})
