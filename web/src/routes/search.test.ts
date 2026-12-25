import { describe, expect, test } from "bun:test"

import {
  clusterEventsSearch,
  servicePlace,
  databaseSearch,
  objectStorageSearch,
  serviceSearch,
} from "@/routes/search"

describe("service places", () => {
  test("a place names its tab, and a part of Settings its anchor", () => {
    expect(servicePlace("variables")).toEqual({ tab: "variables" })
    expect(servicePlace("compute")).toEqual({ tab: "settings", hash: "compute" })
    expect(servicePlace("usage")).toEqual({ tab: "usage" })
    expect(servicePlace("events")).toEqual({ tab: "logs", source: "events" })
    expect(servicePlace("yaml")).toEqual({ tab: "settings", mode: "yaml" })
    expect(servicePlace("overview")).toEqual({})
  })

  test("a tab and its own view are kept; a view of another tab or an unknown tab is dropped", () => {
    expect(serviceSearch.parse({ tab: "usage" })).toEqual({ tab: "usage" })
    expect(serviceSearch.parse({ tab: "settings", mode: "yaml" })).toMatchObject({
      tab: "settings",
      mode: "yaml",
    })
    expect(serviceSearch.parse({ tab: "deployments", mode: "yaml" })).toMatchObject({
      tab: "deployments",
      mode: undefined,
    })
    expect(serviceSearch.parse({ tab: "nonsense" })).toMatchObject({ tab: undefined })
  })
})

describe("the events", () => {
  test("are on Logs, and their old addresses still open them for the same replica", () => {
    const events = { tab: "logs", source: "events", pod: "web-1" } as const
    expect(serviceSearch.parse({ tab: "deployments", mode: "events", pod: "web-1" })).toMatchObject(
      events,
    )
    expect(serviceSearch.parse({ tab: "events", pod: "web-1" })).toMatchObject(events)
    expect(databaseSearch.parse({ tab: "events", pod: "web-1" })).toEqual(events)
    expect(objectStorageSearch.parse({ tab: "events", pod: "web-1" })).toEqual(events)
  })

  test("are asked for on Logs only", () => {
    expect(databaseSearch.parse({ tab: "logs", source: "events" }).source).toBe("events")
    expect(databaseSearch.parse({ tab: "backups", source: "events" }).source).toBeUndefined()
    expect(serviceSearch.parse({ tab: "usage", source: "events" }).source).toBeUndefined()
  })
})

describe("the logs of the previous run", () => {
  test("and one container's are asked for in the address, on Logs only", () => {
    expect(serviceSearch.parse({ tab: "logs", previous: true }).previous).toBe(true)
    expect(serviceSearch.parse({ tab: "usage", previous: true }).previous).toBeUndefined()
    expect(databaseSearch.parse({ tab: "logs", previous: "true" }).previous).toBe(true)
    expect(serviceSearch.parse({ tab: "logs", previous: false }).previous).toBe(false)
    expect(serviceSearch.parse({ tab: "logs" }).previous).toBeUndefined()
    expect(serviceSearch.parse({ tab: "logs", container: "app" }).container).toBe("app")
    expect(serviceSearch.parse({ tab: "usage", container: "app" }).container).toBeUndefined()
  })
})

describe("a domain's page", () => {
  test("is on Networking only", () => {
    const place = { domain: "a.example.com", route: "web" }
    expect(serviceSearch.parse({ tab: "networking", ...place })).toMatchObject(place)
    expect(serviceSearch.parse({ tab: "usage", ...place }).domain).toBeUndefined()
  })
})

describe("an open file", () => {
  const open = { container: "web", path: "/app", file: "server.js" }
  test("belongs to Files, and its path is a full one", () => {
    expect(serviceSearch.parse({ tab: "files", pod: "web-1", ...open })).toMatchObject({
      pod: "web-1",
      ...open,
    })
    expect(serviceSearch.parse({ tab: "logs", ...open })).not.toHaveProperty("path")
    expect(serviceSearch.parse({ tab: "files", ...open, path: "app" })).not.toHaveProperty("file")
  })
})

describe("database places", () => {
  test("a tab, Settings' YAML view, and a pod where logs and events take one", () => {
    expect(databaseSearch.parse({ tab: "overview" })).toEqual({})
    expect(databaseSearch.parse({ tab: "settings", mode: "yaml" })).toEqual({
      tab: "settings",
      mode: "yaml",
    })
    expect(databaseSearch.parse({ tab: "backups", mode: "yaml", pod: "pg-1" })).toEqual({
      tab: "backups",
    })
    expect(databaseSearch.parse({ tab: "logs", pod: "pg-1" })).toEqual({
      tab: "logs",
      pod: "pg-1",
    })
    expect(databaseSearch.parse({ tab: "deployments" })).toEqual({})
  })
})

describe("the cluster's events", () => {
  test("filters are kept; an unknown type falls back to warnings", () => {
    const search = { type: "all", namespace: "shop", q: "web" } as const
    expect(clusterEventsSearch.parse(search)).toEqual(search)
    expect(clusterEventsSearch.parse({ type: "nonsense" }).type).toBeUndefined()
  })
})
