import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Pod, Service } from "@/model/service"
import {
  colours,
  historyState,
  measured,
  nearLimit,
  notesFor,
  outOfMemory,
  podsAtEnd,
  seriesOf,
  serviceUsage,
  storeName,
  sumUsage,
  templateAmounts,
  total,
  usageBar,
  type ProjectUsage,
  type ServiceMetrics,
} from "@/model/usage"
import {
  container,
  containerStatus,
  origin,
  pod as podOf,
  projectUsage,
  service as serviceOf,
} from "@/test/fixtures"
import { present } from "@/test/present"

const pod = (name: string, extra: Partial<Pod> = {}) => podOf({ name, ...extra })

const service = (
  pods: Pod[],
  resources: Schemas.ContainerResources,
  kind: Service["kind"] = "Deployment",
) =>
  serviceOf({
    kind,
    name: "web",
    pods,
    containers: [container({ name: "web", resources })],
  })

const usage = (pods: [string, number, number][]): ProjectUsage =>
  projectUsage({
    id: "projects/shop/usage",
    pods: {
      items: pods.map(([name, cpu, memory]) => ({
        pod: name,
        cpuMillicores: cpu,
        memoryBytes: memory,
        containers: [],
        origin: origin("PodMetrics", name),
      })),
    },
  })

const MiB = 2 ** 20

describe("requests and limits", () => {
  test("a limit is known only when every container sets one", () => {
    const s = {
      ...service([], {}),
      containers: [
        container({
          name: "a",
          resources: { requests: { cpu: "100m" }, limits: { memory: "256Mi" } },
        }),
        container({ name: "b", resources: { requests: { cpu: "50m" } } }),
        container({
          name: "init",
          init: true,
          resources: { limits: { memory: "1Gi" } },
        }),
      ],
    }
    const { requests, limits } = templateAmounts(s)
    expect(requests.cpu).toBe(150)
    expect(limits.memory).toBe(undefined)
  })
})

describe("live usage", () => {
  const web = service([pod("web-1"), pod("web-2", { ready: false })], {
    requests: { cpu: "100m", memory: "128Mi" },
    limits: { memory: "256Mi" },
  })

  test("a replica metrics-server has no sample of counts in no total", () => {
    const rows = measured(web, usage([["web-1", 40, 100 * MiB]]))
    expect(sumUsage(rows)).toStrictEqual({ cpu: 40, memory: 100 * MiB, pods: 1 })
    expect(
      notesFor(present(rows[1]), { memory: 128 * MiB }, { memory: 256 * MiB }).map((n) => n.kind),
    ).toStrictEqual(["no-sample"])
  })

  const stopped = (name: string, at: string, reason = "OOMKilled") =>
    containerStatus({
      name,
      ready: true,
      restarts: 1,
      lastTermination: { exitCode: 137, reason, finishedAt: at },
    })

  test("a replica whose container last stopped OOMKilled says so, with the latest stop", () => {
    const p = pod("w", {
      containerStatuses: [
        stopped("app", "2026-11-29T08:00:00Z"),
        stopped("sidecar", "2026-11-29T09:00:00Z"),
        stopped("cache", "2026-11-29T10:00:00Z", "Error"),
      ],
    })
    expect(outOfMemory(p)).toStrictEqual({ at: "2026-11-29T09:00:00Z" })
    expect(notesFor({ pod: p, cpu: 10, memory: 100 * MiB }, {}, {})).toStrictEqual([
      { kind: "oom", at: "2026-11-29T09:00:00Z" },
    ])
  })

  test("a container stopped OOMKilled now counts, and a clean restart does not", () => {
    const now = pod("w", {
      containerStatuses: [
        containerStatus({
          name: "app",
          ready: false,
          restarts: 2,
          terminated: { exitCode: 137, reason: "OOMKilled" },
        }),
      ],
    })
    expect(outOfMemory(now)).toStrictEqual({ at: undefined })
    expect(
      outOfMemory(
        pod("w", {
          containerStatuses: [stopped("app", "2026-11-29T08:00:00Z", "Completed")],
        }),
      ),
    ).toBe(undefined)
    expect(outOfMemory(pod("w"))).toBe(undefined)
  })

  test("a current run that ended another way hides an older OOMKilled", () => {
    const p = pod("w", {
      containerStatuses: [
        {
          ...stopped("app", "2026-11-29T08:00:00Z"),
          ready: false,
          terminated: { exitCode: 1, reason: "Error", finishedAt: "2026-11-29T09:00:00Z" },
        },
      ],
    })
    expect(outOfMemory(p)).toBe(undefined)
  })

  test("use close to the limit is no note: only the kubelet's OOMKilled is", () => {
    const limits = { cpu: 100, memory: 256 * MiB }
    expect(notesFor({ pod: pod("w"), cpu: 99, memory: 255 * MiB }, {}, limits)).toStrictEqual([])
    // Above the request matters only without a limit: with one, the limit is the wall.
    const over = notesFor({ pod: pod("w"), cpu: 10, memory: 200 * MiB }, { memory: 128 * MiB }, {})
    expect(over.map((n) => n.kind)).toStrictEqual(["memory-over-request"])
  })

  test("a replica is near its maximum from 90%, and never without one", () => {
    expect(nearLimit(231 * MiB, 256 * MiB)).toBe(true)
    expect(nearLimit(200 * MiB, 256 * MiB)).toBe(false)
    expect(nearLimit(200 * MiB)).toBe(false)
  })

  test("the services table shows a service only with a measured replica", () => {
    expect(serviceUsage(web, usage([["web-1", 40, 255 * MiB]]))).toStrictEqual({
      cpu: 40,
      memory: 255 * MiB,
      pods: 1,
      outOfMemory: false,
    })
    const killed = service(
      [
        pod("web-1", {
          containerStatuses: [stopped("web", "2026-11-29T08:00:00Z")],
        }),
      ],
      {},
    )
    expect(serviceUsage(killed, usage([["web-1", 40, 100 * MiB]]))?.outOfMemory).toBe(true)
    expect(serviceUsage(web, usage([]))).toBe(undefined)
    expect(serviceUsage(service([pod("job-1")], {}, "CronJob"), usage([]))).toBe(undefined)
  })
})

describe("history", () => {
  const series = [
    { pod: "web-a", values: [1, null, 3] },
    { pod: "web-b", values: [2, null, null] },
  ]

  test("the total sums what was measured and keeps gaps", () => {
    expect(total(series)).toStrictEqual({ pod: "total", values: [3, null, 3] })
  })

  test("the total's reserved and maximum lines count the replicas at the end", () => {
    expect(podsAtEnd(series)).toBe(1)
    expect(podsAtEnd([{ pod: "a", values: [1, null] }])).toBe(1)
    expect(podsAtEnd([])).toBe(0)
  })

  test("no store, a refused read, a failed read and no data are four states", () => {
    const answered = (samples: ServiceMetrics["samples"]): ServiceMetrics => ({
      id: "projects/shop/services/deployment/web/metrics",
      source: { service: "observability/vm:8428", via: "service-proxy" },
      range: "1h",
      step: 15,
      end: "2026-11-29T09:00:00Z",
      samples,
      errors: [],
    })
    const unread = (code: number) =>
      historyState(answered({ error: { code, reason: "", message: "" } }), false)
    expect([404, 403, 503].map(unread)).toStrictEqual(["not-installed", "refused", "failed"])
    expect(historyState(answered({ items: [] }), false)).toBe("empty")
    expect(
      historyState({ ...answered({ items: [] }), historyUnavailable: "disabled-by-admin" }, false),
    ).toBe("disabled")
    expect(historyState(undefined, true)).toBe("failed")
    expect(historyState(undefined, false)).toBe("loading")
  })

  test("samples are placed on the range's steps, each pod a line, without a sample a gap", () => {
    const at = (second: number) => new Date(second * 1000).toISOString()
    const sample = (pod: string, second: number, usage: Record<string, string>) => ({
      metadata: { name: pod },
      timestamp: at(second),
      window: "120s",
      usage,
    })
    const { times, cpu, memory } = seriesOf({
      id: "projects/shop/services/deployment/web/metrics",
      source: { service: "observability/vm:8428", via: "service-proxy" },
      range: "1h",
      step: 1_800,
      end: at(7_200),
      samples: {
        items: [
          sample("web-b", 3_600, { cpu: "500000n", memory: "1Mi" }),
          sample("web-a", 5_400, { memory: "2048" }),
        ],
      },
      errors: [],
    })
    expect(times).toStrictEqual([3_600, 5_400, 7_200])
    expect(cpu).toStrictEqual([{ pod: "web-b", values: [0.5, null, null] }])
    expect(memory).toStrictEqual([
      { pod: "web-a", values: [null, 2048, null] },
      { pod: "web-b", values: [1_048_576, null, null] },
    ])
  })

  test("current replicas take the palette in order, replaced ones the grey", () => {
    const all = [...series, { pod: "web-old", values: [] }, { pod: "web-c", values: [] }]
    expect(colours(all, new Set(["web-old"]))).toStrictEqual([
      "var(--chart-1)",
      "var(--chart-2)",
      "var(--chart-5)",
      "var(--chart-3)",
    ])
  })
})

describe("usage bar", () => {
  test("marks use over the request, and is fine otherwise, however close to the limit", () => {
    expect(usageBar({ used: 99, limit: 100 }).tone).toBe("ok")
    expect(usageBar({ used: 60, request: 50, limit: 100 }).tone).toBe("over")
    expect(usageBar({ used: 40, request: 50, limit: 100 })).toStrictEqual({
      share: 0.4,
      mark: 0.5,
      tone: "ok",
    })
  })

  test("without a limit the room is a quarter over the larger of use and request", () => {
    expect(usageBar({ used: 80, request: 40 })).toMatchObject({ share: 0.8, mark: 0.4 })
  })
})

test("a store is named by its product, or by its service when the name does not tell", () => {
  expect(storeName("observability/vmsingle-vm-victoria-metrics-k8s-stack:8428")).toBe(
    "VictoriaMetrics",
  )
  expect(storeName("monitoring/prometheus-operated:9090")).toBe("Prometheus")
  expect(storeName("monitoring/mimir:8080")).toBe("mimir")
})
