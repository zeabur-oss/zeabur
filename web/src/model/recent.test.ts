import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  datedReleases,
  failedRunOf,
  lastStops,
  placeOf,
  samplesSince,
  sinceOf,
  startsLate,
  statefulSetOf,
  wentBack,
} from "@/model/recent"
import type { Pod } from "@/model/service"
import { historyState, limitAt, limitOver } from "@/model/usage"
import { containerStatus, diagnosis, pod, service } from "@/test/fixtures"

const release = (
  name: string,
  createdAt: string,
  extra: Partial<Schemas.WorkloadRelease> = {},
): Schemas.WorkloadRelease => ({
  name,
  createdAt,
  current: false,
  images: [],
  pods: { ready: 0, total: 0 },
  revision: 1,
  template: {},
  templateYaml: "",
  ...extra,
})

const day = (n: number) => `2026-10-${n}T00:00:00Z`

describe("deployments on the axis", () => {
  test("each stands at the time it was made", () => {
    const dated = datedReleases([release("b", day(24), { current: true }), release("a", day(20))])
    expect(dated.map((d) => d.release.name)).toEqual(["b", "a"])
    expect(dated[0]?.at).toBe(Date.parse(day(24)) / 1000)
  })

  test("one that is in use again has no time, since the cluster records only its first", () => {
    const back = release("a", day(20), { current: true, earlierRevisions: [1] })
    const releases = [back, release("b", day(24))]
    expect(datedReleases(releases).map((d) => d.release.name)).toEqual(["b"])
    expect(wentBack(releases)?.name).toBe("a")
    expect(wentBack([release("b", day(24), { current: true })])).toBeUndefined()
  })

  test("a place on the axis is a share of it", () => {
    expect(placeOf({ from: 100, to: 200 }, 125)).toBe(0.25)
  })
})

describe("from when a history is known", () => {
  const span = { from: Date.parse(day(19)) / 1000, to: Date.parse(day(26)) / 1000 }

  test("only a history that begins inside the range is said", () => {
    expect(startsLate(span, day(22))).toBe(day(22))
    expect(startsLate(span, day(18))).toBeUndefined()
    expect(startsLate(span, undefined)).toBeUndefined()
  })

  test("a first sample a step late is the store's step, not a gap", () => {
    expect(startsLate(span, "2026-10-19T00:05:00Z", 600)).toBeUndefined()
  })

  const metrics = (...times: string[]) => ({
    step: 600,
    samples: {
      items: times.map((timestamp) => ({
        metadata: { name: "web-1" },
        timestamp,
        usage: {},
        window: "120s",
      })),
    },
  })

  test("the store's history begins at its first sample of any replica", () => {
    const store = metrics(day(23), day(21), day(24))
    expect(samplesSince(span, store, day(1))).toBe(day(21))
    expect(samplesSince(span, metrics())).toBeUndefined()
  })

  test("nothing is missing from before the service was made", () => {
    expect(samplesSince(span, metrics("2026-10-21T00:10:00Z"), day(21))).toBeUndefined()
  })
})

const stopped = (finishedAt: string, outOfMemory: boolean): Schemas.ContainerTermination => ({
  exitCode: 137,
  finishedAt,
  outOfMemory,
})
const crashed = pod({
  name: "web-1",
  ready: false,
  createdAt: day(20),
  containerStatuses: [
    containerStatus({
      name: "web",
      restarts: 3,
      waiting: { reason: "CrashLoopBackOff" },
      lastTermination: stopped(day(25), true),
    }),
  ],
})
const running = (name: string, createdAt: string): Pod =>
  pod({ name, ready: true, createdAt, containerStatuses: [containerStatus({ name: "web" })] })

test("the cluster itself knows the last stop of each container that started again", () => {
  expect(lastStops([running("web-2", day(21)), crashed])).toEqual([
    { pod: "web-1", container: "web", at: day(25), exitCode: 137, outOfMemory: true, restarts: 3 },
  ])
})

describe("since when a service stands as it does", () => {
  const of = (health: "ok" | "fail" | "progress", pods: Pod[]) =>
    sinceOf({ pods, status: { health } })

  test("a failing one since its last stop", () => {
    expect(of("fail", [running("web-2", day(21)), crashed])).toEqual({ as: "stopped", at: day(25) })
  })

  test("a healthy one since its newest replica started", () => {
    expect(of("ok", [running("a", day(20)), running("b", day(22))])).toEqual({
      as: "started",
      at: day(22),
    })
  })

  test("one whose replica never ran waits since the replica was made", () => {
    const waiting = pod({
      ready: false,
      createdAt: day(24),
      containerStatuses: [containerStatus({ waiting: { reason: "ImagePullBackOff" } })],
    })
    expect(of("fail", [waiting])).toEqual({ as: "waiting", at: day(24) })
  })

  test("nothing is said without replicas, or while something else is on its way", () => {
    expect(of("ok", [])).toBeUndefined()
    expect(of("progress", [running("a", day(20))])).toBeUndefined()
  })
})

describe("the run whose last lines are shown", () => {
  test("is the one before the restart while the container waits to start again", () => {
    const failing = service({ pods: [running("web-2", day(21)), crashed] })
    failing.status = { ...failing.status, health: "fail" }
    expect(failedRunOf(failing)).toMatchObject({
      pod: "web-1",
      container: "web",
      previous: true,
    })
  })

  test("is still the one before the restart while a crashing container runs again", () => {
    const again = pod({
      name: "web-1",
      ready: false,
      cause: "crashing",
      containerStatuses: [
        containerStatus({ name: "web", restarts: 4, lastTermination: stopped(day(25), false) }),
      ],
    })
    const failing = service({ pods: [again] })
    failing.status = { ...failing.status, health: "fail" }
    expect(failedRunOf(failing)?.previous).toBe(true)
  })

  test("a replica the cause names comes first", () => {
    const other = running("web-9", day(21))
    const failing = service({ pods: [crashed, other], diagnoses: [diagnosis({ pods: ["web-9"] })] })
    failing.status = { ...failing.status, health: "fail" }
    expect(failedRunOf(failing)?.pod).toBe("web-9")
  })

  test("is another one after the next stop", () => {
    const after = (restarts: number) => {
      const failing = service({
        pods: [pod({ ready: false, containerStatuses: [containerStatus({ restarts })] })],
      })
      failing.status = { ...failing.status, health: "fail" }
      return failedRunOf(failing)?.stop
    }
    expect(after(4)).not.toBe(after(3))
  })

  test("an init container that ended well is not the one that fails", () => {
    const migrated = containerStatus({ name: "migrate", init: true, terminated: { exitCode: 0 } })
    const app = containerStatus({ terminated: { exitCode: 1 } })
    const failing = service({ pods: [pod({ ready: false, containerStatuses: [migrated, app] })] })
    failing.status = { ...failing.status, health: "fail" }
    expect(failedRunOf(failing)?.container).toBe(app.name)
  })

  test("a service that works, or never ran, has none", () => {
    expect(failedRunOf(service({ pods: [crashed] }))).toBeUndefined()
  })
})

test("a database's replicas are asked for by the name they share", () => {
  expect(statefulSetOf("sessions-rs0-2")).toEqual({ kind: "StatefulSet", name: "sessions-rs0" })
  expect(statefulSetOf("worker-84c2d-h7j6k")).toBeUndefined()
  expect(statefulSetOf(undefined)).toBeUndefined()
})

test("the limit follows how many replicas ran at each time", () => {
  const series = [
    { pod: "a", values: [1, 1, null] },
    { pod: "b", values: [null, 1, null] },
  ]
  expect(limitOver(series, 256)).toEqual([256, 512, null])
  expect(limitAt(series, 256, 0)).toBe(256)
  expect(limitAt(series, 256)).toBe(512)
})

test("a history request that failed is not an empty history", () => {
  expect(historyState(undefined, true)).toBe("failed")
  expect(historyState(undefined, false)).toBe("loading")
})
