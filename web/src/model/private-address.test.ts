import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { imagePorts, exposureOf, likelyPort } from "@/model/private-address"
import type { Service } from "@/model/service"
import { build, container, service } from "@/test/fixtures"

const workload = (kind: Service["kind"], fields: Partial<Service> = {}) =>
  service({
    kind,
    name: "web",
    namespace: "shop",
    containers: [container()],
    selector: { matchLabels: { app: "web" } },
    ...fields,
  })

describe("a private address for a service with none", () => {
  test("is refused when the selector has matchExpressions, and for a Job", () => {
    const expressions = workload("Deployment", {
      selector: { matchLabels: { app: "web" }, expressions: true },
    })
    expect(exposureOf(expressions)).toStrictEqual({
      can: false,
      why: "expressions",
    })
    expect(exposureOf(workload("Job", { selector: null }))).toStrictEqual({
      can: false,
      why: "kind",
    })
  })
})

describe("the port it suggests", () => {
  test("is the readiness probe's, by number or by the name of a declared port", () => {
    const probe = (port: string) =>
      workload("Deployment", {
        containers: [
          container({
            probes: { readiness: { handler: "httpGet", port } },
            ports: [{ port: 9090 }, { name: "http", port: 8080 }],
          }),
        ],
      })
    expect(likelyPort(probe("3000"))).toBe(3000)
    expect(likelyPort(probe("http"))).toBe(8080)
  })

  test("is else the first TCP port declared, else none", () => {
    const ports = (list: Schemas.ContainerPort[]) =>
      workload("Deployment", { containers: [container({ ports: list })] })
    expect(likelyPort(ports([{ port: 53, protocol: "UDP" }, { port: 8080 }]))).toBe(8080)
    expect(likelyPort(ports([]))).toBeUndefined()
  })
})

describe("the ports the image of a Build declares", () => {
  const built = (exposedPorts?: string[]) =>
    build({
      name: "web",
      repository: "zot.zot.svc:5000/shop/web",
      latestImage: "zot.zot.svc:5000/shop/web:main-1-aaaaaaa",
      exposedPorts,
    })
  const running = (fields: Partial<Schemas.Container> = {}) =>
    workload("Deployment", {
      buildSources: { web: { build: "web", candidates: ["web"], reason: "repository" } },
      containers: [container({ image: "zot.zot.svc:5000/shop/web:main-1-aaaaaaa", ...fields })],
    })

  test("are suggested when the service does not use them yet, TCP only", () => {
    expect(imagePorts(running(), [built(["3000/tcp", "53/udp"])])).toStrictEqual([3000])
    expect(imagePorts(running(), [built(["8080", "3000/TCP"])])).toStrictEqual([3000, 8080])
  })

  test("are left out when a container declares them or a Service has them", () => {
    const declared = running({ ports: [{ port: 3000 }] })
    expect(imagePorts(declared, [built(["3000/tcp", "9000/tcp"])])).toStrictEqual([9000])
    const endpoint = { ports: [{ port: 9000 }] }
    expect(imagePorts(declared, [built(["3000/tcp", "9000/tcp"])], [endpoint])).toStrictEqual([])
  })

  test("are none when the image declares none or no Build made the image", () => {
    expect(imagePorts(running(), [built()])).toStrictEqual([])
    expect(imagePorts(running(), [])).toStrictEqual([])
    const other = { ...built(["3000/tcp"]), name: "api", repository: "zot.zot.svc:5000/shop/api" }
    expect(imagePorts(running(), [other])).toStrictEqual([])
    const ambiguous = { ...running(), buildSources: { web: { candidates: ["web", "dev"] } } }
    expect(imagePorts(ambiguous, [built(["3000/tcp"])])).toStrictEqual([])
  })

  test("are none when the container runs an older image than the Build's newest", () => {
    const older = running({ image: "zot.zot.svc:5000/shop/web:main-0-bbbbbbb" })
    expect(imagePorts(older, [built(["8080/tcp"])])).toStrictEqual([])
  })

  test("ignore an init container's image", () => {
    const service = workload("Deployment", {
      containers: [
        container({ name: "setup", init: true, image: "zot.zot.svc:5000/shop/web:main-1-aaaaaaa" }),
        container({ image: "busybox" }),
      ],
    })
    expect(imagePorts(service, [built(["3000/tcp"])])).toStrictEqual([])
  })
})
