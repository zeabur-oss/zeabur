import { describe, test, expect } from "bun:test"

import { aboveRequest, busiest, outOfMemory, rowWarnings } from "@/model/usage-warning"
import { containerStatus, origin, pod, projectUsage, service as serviceOf } from "@/test/fixtures"

const MiB = 2 ** 20

describe("usage above the request", () => {
  test("says the container uses more than it reserves", () => {
    expect(aboveRequest("cpu", "100m", 0.3)).toStrictEqual({ request: 0.1 })
    expect(aboveRequest("cpu", "500m", 0.3)).toBeUndefined()
    expect(aboveRequest("bytes", "256Mi", 300 * MiB)).toStrictEqual({ request: 256 * MiB })
  })

  test("follows what is typed, in any form the field takes", () => {
    expect(aboveRequest("bytes", "256 MiB", 300 * MiB)).toStrictEqual(
      aboveRequest("bytes", "256Mi", 300 * MiB),
    )
  })

  test("says nothing without usage, without a request or with text that is no amount", () => {
    expect(aboveRequest("bytes", "1Mi", undefined)).toBeUndefined()
    expect(aboveRequest("bytes", "", 300 * MiB)).toBeUndefined()
    expect(aboveRequest("cpu", "abc", 5)).toBeUndefined()
  })
})

describe("containers that ran out of memory", () => {
  const ended = (name: string, over: boolean, finished?: string) =>
    containerStatus({
      name,
      lastTermination: { exitCode: 137, outOfMemory: over, finishedAt: finished },
    })
  const service = serviceOf({
    pods: [
      pod({
        name: "a",
        containerStatuses: [ended("app", true, "2026-11-28T10:00:00Z")],
      }),
      pod({
        name: "b",
        containerStatuses: [
          ended("app", true, "2026-11-29T08:00:00Z"),
          ended("sidecar", false, "2026-11-29T09:00:00Z"),
        ],
      }),
    ],
  })

  test("names each container whose last run went over its memory limit, with the latest time", () => {
    expect(outOfMemory(service).get("app")).toStrictEqual({ at: "2026-11-29T08:00:00Z" })
  })

  test("leave out a container that stopped for another reason", () => {
    expect(outOfMemory(service).get("sidecar")).toBeUndefined()
  })

  test("reads the current stop of a run that has ended before the one before it", () => {
    const run = (terminated: boolean, last: boolean) =>
      serviceOf({
        pods: [
          pod({
            name: "job",
            containerStatuses: [
              containerStatus({
                name: "task",
                terminated: {
                  exitCode: 137,
                  outOfMemory: terminated,
                  finishedAt: "2026-11-29T10:00:00Z",
                },
                lastTermination: {
                  exitCode: 137,
                  outOfMemory: last,
                  finishedAt: "2026-11-28T10:00:00Z",
                },
              }),
            ],
          }),
        ],
      })
    expect(outOfMemory(run(true, false)).get("task")).toStrictEqual({
      at: "2026-11-29T10:00:00Z",
    })
    expect(outOfMemory(run(false, true)).get("task")).toBeUndefined()
  })
})

describe("the busiest pod of a service", () => {
  const service = serviceOf({ pods: [pod({ name: "a" }), pod({ name: "b" })] })
  const usedBy = (name: string, cpuMillicores: number, memoryBytes: number) => ({
    pod: name,
    cpuMillicores,
    memoryBytes,
    origin: origin("PodMetrics", name),
    containers: [{ name: "app", cpuMillicores, memoryBytes }],
  })

  test("takes each container's most from the service's own pods", () => {
    const usage = projectUsage({
      pods: {
        items: [
          usedBy("a", 100, 5 * MiB),
          usedBy("b", 300, 2 * MiB),
          usedBy("other", 900, 900 * MiB),
        ],
      },
    })
    expect(busiest(service, usage).get("app")).toStrictEqual({ cpu: 0.3, memory: 5 * MiB })
  })

  test("is empty without usage", () => {
    expect(busiest(service, undefined).get("app")).toBeUndefined()
  })
})

describe("the warnings under a CPU or memory row", () => {
  const amounts = { cpuRequest: "100m", cpuLimit: "", memoryRequest: "256Mi", memoryLimit: "512Mi" }
  const stopped = { at: "2026-11-29T08:00:00Z" }

  test("read the row's own request and the usage of the same resource", () => {
    expect(rowWarnings("cpu", amounts, { cpu: 0.2, memory: 0 }, undefined)).toStrictEqual({
      aboveRequest: { request: 0.1, used: 0.2 },
      outOfMemory: undefined,
    })
    expect(
      rowWarnings("bytes", amounts, { cpu: 5, memory: 300 * MiB }, undefined)?.aboveRequest,
    ).toStrictEqual({ request: 256 * MiB, used: 300 * MiB })
  })

  test("the memory row says the container ran out of memory, with or without usage", () => {
    expect(rowWarnings("bytes", amounts, undefined, stopped)?.outOfMemory).toStrictEqual(stopped)
    expect(rowWarnings("cpu", amounts, undefined, stopped)).toBeUndefined()
  })

  test("have nothing to say without a sample or when usage is fine", () => {
    expect(rowWarnings("cpu", amounts, undefined, undefined)).toBeUndefined()
    expect(rowWarnings("cpu", amounts, { cpu: 0.05, memory: 0 }, undefined)).toBeUndefined()
  })
})
