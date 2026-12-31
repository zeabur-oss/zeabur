import { describe, test, expect } from "bun:test"

import { aboveRequest, busiest, rowWarnings } from "@/model/usage-warning"
import { origin, pod, projectUsage, service as serviceOf } from "@/test/fixtures"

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
