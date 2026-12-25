import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { around, listParams, slowest, stepBefore, whyNoRequests } from "@/model/request-log"

describe("the list", () => {
  test("a time from a chart takes the place of the range", () => {
    expect(listParams({}, 100)).toMatchObject({ range: "1h", limit: 100 })
    const step = stepBefore(Date.parse("2026-12-25T08:40:00Z") / 1000, 60)
    const params = listParams({ range: "24h", ...step }, 100)
    expect(params).toMatchObject({
      from: "2026-12-25T08:39:00.000Z",
      to: "2026-12-25T08:40:00.000Z",
    })
    expect(params).not.toHaveProperty("range")
  })

  test("a slow point asks for a response time that its slowest requests exceed", () => {
    expect(slowest(30)).toBe(5000)
    expect(slowest(0.9)).toBe(500)
    expect(slowest(0.5)).toBe(100)
    expect(slowest(0.04)).toBeUndefined()
    expect(slowest(null)).toBeUndefined()
  })

  test("the logs around a request start before it and end after it", () => {
    const request = {
      startedAt: "2026-12-25T08:39:21.5Z",
      endedAt: "2026-12-25T08:39:51.5Z",
      method: "POST",
      path: "/api/checkout",
    }
    expect(around(request)).toEqual({
      from: "2026-12-25T08:39:11.500Z",
      to: "2026-12-25T08:40:01.500Z",
    })
  })
})

describe("an empty list", () => {
  const traefik = (change: Partial<Schemas.Installation>): Schemas.CapabilityList => ({
    catalogueCommit: "",
    items: [
      {
        name: "ingress",
        existing: true,
        evidence: [],
        components: [],
        installations: [
          {
            component: "traefik",
            displayName: "Traefik Proxy",
            source: "zeabur",
            running: true,
            ...change,
          },
        ],
      },
    ],
  })
  const web = { routeNames: ["web"] }

  test("says what keeps requests out before it says there were none", () => {
    expect(whyNoRequests({ status: "5xx" }, web, traefik({}))).toBe("no-match")
    expect(whyNoRequests({}, { routeNames: [] }, traefik({}))).toBe("no-domain")
    expect(whyNoRequests({}, web, traefik({ source: "k3s" }))).toBe("elsewhere")
    expect(whyNoRequests({}, web, traefik({ tested: "41.0.0", upgrade: "behind-minor" }))).toBe(
      "outdated",
    )
    expect(whyNoRequests({}, web, traefik({}))).toBe("none")
    expect(whyNoRequests({}, web, traefik({ source: "helm-chart" }))).toBe("none")
    expect(whyNoRequests({}, web, undefined)).toBe("none")
  })
})
