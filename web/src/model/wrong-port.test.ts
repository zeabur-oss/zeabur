import { describe, expect, test } from "bun:test"

import { wrongPort } from "@/model/wrong-port"
import {
  build as buildOf,
  container,
  containerStatus,
  diagnosis,
  pod,
  service as serviceOf,
} from "@/test/fixtures"

const IMAGE = "zot.zot.svc:5000/lab/checkout:main-1-5d41402"
const NOW = Date.parse("2026-10-26T09:00:00Z")
const ago = (seconds: number) => new Date(NOW - seconds * 1000).toISOString()

const build = (exposedPorts?: string[]) =>
  buildOf({
    name: "checkout",
    repository: "zot.zot.svc:5000/lab/checkout",
    latestImage: IMAGE,
    exposedPorts,
  })

const refused = (
  output = "dial tcp 10.42.2.31:8080: connect: connection refused",
  refusedPort: number | null = 8080,
) =>
  diagnosis({
    kind: "probeFailure",
    container: "checkout",
    pods: ["checkout-1"],
    cause: {
      key: "diagnosis.probeFailure.cause.readiness",
      params: { container: "checkout", count: "28", output },
    },
    why: { key: "diagnosis.probeFailure.why.readiness" },
    fix: { key: "diagnosis.probeFailure.fix.readiness" },
    evidence: [],
    refusedPort,
  })

const checkout = ({ started = 300, ready = false, diagnoses = [refused()] } = {}) =>
  serviceOf({
    kind: "Deployment",
    name: "checkout",
    namespace: "lab",
    containers: [
      container({
        name: "checkout",
        image: IMAGE,
        ports: [{ port: 8080 }],
        probes: { readiness: { handler: "TCP", port: "8080" } },
      }),
    ],
    pods: [
      pod({
        name: "checkout-1",
        containerStatuses: [containerStatus({ name: "checkout", ready, startedAt: ago(started) })],
      }),
    ],
    diagnoses,
  })

describe("a built service that doesn't listen on its port", () => {
  test("is said once its traffic check has been refused for more than a minute", () => {
    const wrong = wrongPort(checkout(), [build(["3000/tcp"])], NOW)
    expect(wrong?.port).toBe(8080)
    expect(wrong?.diagnosis.kind).toBe("probeFailure")
  })

  test("is not said while a slow app still has its first minute to start listening", () => {
    expect(wrongPort(checkout({ started: 40 }), [build(["3000/tcp"])], NOW)).toBeUndefined()
  })

  test("is not said when the check fails for another reason", () => {
    const timeout = refused("dial tcp 10.42.2.31:8080: i/o timeout", null)
    expect(wrongPort(checkout({ diagnoses: [timeout] }), [build()], NOW)).toBeUndefined()
  })

  test("is not said of a service no Build makes", () => {
    expect(wrongPort(checkout(), [], NOW)).toBeUndefined()
  })

  test("offers the port the image declares when it differs", () => {
    expect(wrongPort(checkout(), [build(["3000/tcp", "9000/tcp"])], NOW)?.offer).toStrictEqual({
      container: "checkout",
      from: 8080,
      to: 3000,
    })
  })

  test("offers nothing when the image declares the refused port or only UDP ports", () => {
    expect(wrongPort(checkout(), [build(["8080/tcp", "3000/tcp"])], NOW)?.offer).toBeUndefined()
    expect(wrongPort(checkout(), [build(["53/udp"])], NOW)?.offer).toBeUndefined()
  })

  test("is still said, without an offer, when the image declares no port", () => {
    const wrong = wrongPort(checkout(), [build()], NOW)
    expect(wrong?.port).toBe(8080)
    expect(wrong?.offer).toBeUndefined()
  })

  test("is not said once the container is ready again", () => {
    expect(wrongPort(checkout({ ready: true }), [build(["3000/tcp"])], NOW)).toBeUndefined()
  })

  test("offers only the port of the container whose check failed", () => {
    const service = checkout()
    const sidecar = container({
      name: "sidecar",
      image: "zot.zot.svc:5000/lab/sidecar:main-1-5d41402",
    })
    const withSidecar = { ...service, containers: [sidecar, ...service.containers] }
    const sidecarBuild = buildOf({
      name: "sidecar",
      repository: "zot.zot.svc:5000/lab/sidecar",
      latestImage: sidecar.image,
      exposedPorts: ["9000/tcp"],
    })
    expect(wrongPort(withSidecar, [sidecarBuild, build(["3000/tcp"])], NOW)?.offer).toStrictEqual({
      container: "checkout",
      from: 8080,
      to: 3000,
    })
    expect(wrongPort(withSidecar, [sidecarBuild, build()], NOW)?.offer).toBeUndefined()
  })

  test("takes the port from the diagnosed container, not from one before it", () => {
    const service = checkout()
    const sidecar = container({
      name: "sidecar",
      image: "zot.zot.svc:5000/lab/sidecar:main-1-5d41402",
      probes: { readiness: { handler: "TCP", port: "9000" } },
    })
    const withSidecar = { ...service, containers: [sidecar, ...service.containers] }
    const wrong = wrongPort(withSidecar, [build(["3000/tcp"])], NOW)
    expect(wrong?.port).toBe(8080)
    expect(wrong?.offer).toStrictEqual({ container: "checkout", from: 8080, to: 3000 })
  })
})
