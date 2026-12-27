import { describe, expect, test } from "bun:test"

import {
  allFailed,
  requestSeries,
  requestState,
  stoppedAt,
  type ServiceRequests,
} from "@/model/requests"
import { service } from "@/test/fixtures"

const END = "2026-10-14T08:00:00Z"
const web = service({ routeNames: ["web"] })

const point = (
  timestamp: string,
  requests: number,
  serverErrors: number,
  latency: { p50?: number; p95?: number } = {},
) => ({ timestamp, requests, serverErrors, latency })

const answer = (over: Partial<ServiceRequests> = {}): ServiceRequests => ({
  id: "projects/shop/services/deployment/web/requests",
  source: { service: "observability/vmsingle:8428", via: "project-member" },
  range: "6h",
  step: 120,
  end: END,
  lastCounted: "2026-10-14T07:58:00Z",
  latency: {},
  points: { items: [] },
  errors: [],
  ...over,
})

test("disabled history does not suggest installing request metrics", () => {
  expect(
    requestState(
      answer({ historyUnavailable: "disabled-by-admin", lastCounted: undefined }),
      false,
      web,
    ),
  ).toBe("disabled")
})

test("a refused request chart differs from a store that did not answer", () => {
  expect(requestState(answer({ historyUnavailable: "denied" }), false, web)).toBe("denied")
  expect(requestState(answer({ historyUnavailable: "unavailable" }), false, web)).toBe("unreadable")
})

describe("requestSeries", () => {
  const data = answer({
    points: {
      items: [
        point("2026-10-14T07:52:00Z", 40, 10, { p50: 0.02, p95: 0.4 }),
        point("2026-10-14T07:54:00Z", 0, 0),
      ],
    },
  })
  const series = requestSeries(data)
  const last = (values: (number | null)[]) => values.slice(-5)

  test("a step that was not counted is a gap, and one without requests is zero", () => {
    expect(last(series.perMinute)).toEqual([20, 0, null, null, null])
  })

  test("a step without requests has no error rate or response time", () => {
    expect(last(series.failed)).toEqual([0.25, null, null, null, null])
    expect(last(series.p95)).toEqual([0.4, null, null, null, null])
  })

  test("the average leaves out the minutes that were not counted", () => {
    expect(series.requests).toBe(40)
    expect(series.average).toBe(10)
  })
})

describe("requestState", () => {
  const some = { items: [point("2026-10-14T07:52:00Z", 1, 0)] }

  test("a store that cannot be read is not a service without requests", () => {
    const error = { code: 403, reason: "Forbidden", message: "" }
    expect(requestState(answer({ points: { error } }), false, web)).toBe("unreadable")
  })

  test("a service without a domain is told so before the missing component", () => {
    const worker = service({ routeNames: [] })
    expect(requestState(answer({ lastCounted: undefined }), false, worker)).toBe("no-domain")
    expect(requestState(answer({ lastCounted: undefined }), false, web)).toBe("missing")
  })

  test("requests from before the domain was removed still show", () => {
    expect(requestState(answer({ points: some }), false, service({ routeNames: [] }))).toBe(
      "counted",
    )
  })

  test("counted without a request is idle", () => {
    expect(requestState(answer(), false, web)).toBe("idle")
  })
})

test("counting has stopped only once it is later than a minute usually shows up", () => {
  expect(stoppedAt(answer())).toBeUndefined()
  const lastCounted = "2026-10-14T07:20:00Z"
  expect(stoppedAt(answer({ lastCounted }))).toBe(lastCounted)
})

test("only a site that failed every request had none that succeeded", () => {
  expect(allFailed({ requests: 1061, serverErrors: 1061 })).toBe(true)
  expect(allFailed({ requests: 100_000, serverErrors: 99_999 })).toBe(false)
  expect(allFailed({ requests: 0, serverErrors: 0 })).toBe(false)
})
