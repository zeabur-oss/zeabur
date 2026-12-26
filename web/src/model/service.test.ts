import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { layout } from "@/model/layout"
import {
  serviceTitle,
  canonicalKind,
  domainsOf,
  sitesOf,
  envSecretsOf,
  failedBefore,
  imageParts,
  imageTag,
  lastStop,
  logContainers,
  podRuns,
  serviceOfPod,
  type Network,
  type Service,
} from "@/model/service"
import {
  container,
  containerStatus,
  envVar,
  importedEnv,
  mount,
  pod,
  route,
  routeRule,
  service as serviceOf,
} from "@/test/fixtures"

const service = (name: string, fields: Partial<Service> = {}) =>
  serviceOf({
    id: `projects/shop/services/deployment/${name}`,
    kind: "Deployment",
    name,
    role: "worker",
    ...fields,
  })

describe("a service's role", () => {
  test("places a data store in the canvas's data lane", () => {
    const db = service("db", { dataStore: "postgres", role: "data" })
    const laid = layout([service("api"), db], [])
    const lanes = Object.fromEntries(laid.nodes.map((node) => [node.id, node.lane]))
    expect(lanes).toStrictEqual({
      "Deployment/api": "workers",
      "Deployment/db": "data",
    })
  })
})

describe("a service's domains", () => {
  test("come from the routes it names, and only from rules to its own Services", () => {
    const network: Network = {
      endpoints: [],
      routes: [
        route({
          name: "public",
          rules: [
            routeRule({ service: "api", host: "api.example.com" }),
            routeRule({ service: "web", host: "example.com" }),
          ],
          tlsHosts: ["api.example.com"],
        }),
        route({ name: "other", rules: [routeRule({ service: "api", host: "other.example.com" })] }),
      ],
    }
    const api = service("api", { endpointNames: ["api"], routeNames: ["public"] })
    expect(domainsOf(network, api).map((d) => [d.host, d.https])).toStrictEqual([
      ["api.example.com", true],
    ])
  })
})

describe("the domain to open first", () => {
  test("is one that shows the service, before a redirect and a wildcard", () => {
    const rules = ["*.example.com", "www.example.com", "example.com"].map((host) =>
      routeRule({ service: "web", host }),
    )
    const network: Network = {
      endpoints: [],
      routes: [
        route({
          name: "web",
          rules,
          redirects: [{ host: "www.example.com", middleware: "to-apex" }],
        }),
      ],
    }
    const web = service("web", { endpointNames: ["web"], routeNames: ["web"] })
    expect(sitesOf(network, web).map((d) => d.host)).toStrictEqual([
      "example.com",
      "www.example.com",
      "*.example.com",
    ])
  })
})

describe("a service kind in an address", () => {
  test("is spelled as the API spells it, whatever its case", () => {
    expect(canonicalKind("deployment")).toBe("Deployment")
    expect(canonicalKind("DEPLOYMENT")).toBe("Deployment")
    expect(canonicalKind("Deployment")).toBe("Deployment")
    expect(canonicalKind("statefulset")).toBe("StatefulSet")
  })

  test("stays as it is when no workload has that kind, so the page says not found", () => {
    expect(canonicalKind("Widget")).toBe("Widget")
  })
})

describe("the Secrets a service's variables read", () => {
  const source = (kind: Schemas.SourceKind, name: string, key?: string) => ({ kind, name, key })
  const env = (kind: Schemas.SourceKind, name: string, key?: string) =>
    envVar({ source: source(kind, name, key) })
  const imported = (kind: Schemas.SourceKind, name: string) =>
    importedEnv({ source: source(kind, name) })
  test("are those named by env and envFrom once each, not the mounted ones", () => {
    const db = service("db", {
      containers: [
        container({
          name: "db",
          env: [env("Secret", "users", "USER"), env("Secret", "users", "PASSWORD")],
          importedEnv: [imported("Secret", "users"), imported("ConfigMap", "settings")],
          mounts: [mount({ object: { kind: "Secret", name: "tls" } })],
        }),
        container({
          name: "backup",
          env: [env("Secret", "backup-s3", "KEY"), env("ConfigMap", "settings", "PORT")],
          importedEnv: [],
          mounts: [mount({ object: { kind: "Secret", name: "encryption-key" } })],
        }),
      ],
    })
    expect(envSecretsOf(db)).toStrictEqual(["users", "backup-s3"])
  })
})

describe("the service of a pod", () => {
  test("is the one that lists the pod, so a delete names the controller that replaces it", () => {
    const pods = (...names: string[]) => names.map((name) => pod({ name }))
    const services = [
      service("web", { pods: pods("web-7d9-abc") }),
      service("db", { kind: "StatefulSet", pods: pods("db-0") }),
    ]
    expect(serviceOfPod(services, "db-0")?.name).toBe("db")
    expect(serviceOfPod(services, "web-7d9-abc")?.kind).toBe("Deployment")
    expect(serviceOfPod(services, "other-0")).toBe(undefined)
  })

  test("is none for a Job or CronJob pod, which no controller makes again after a delete", () => {
    const pods = (...names: string[]) => names.map((name) => pod({ name }))
    const services = [
      service("migrate", { kind: "Job", pods: pods("migrate-x7k2p") }),
      service("nightly", { kind: "CronJob", pods: pods("nightly-29012-abcde") }),
      service("agent", { kind: "DaemonSet", pods: pods("agent-q8w9e") }),
    ]
    expect(serviceOfPod(services, "migrate-x7k2p")).toBe(undefined)
    expect(serviceOfPod(services, "nightly-29012-abcde")).toBe(undefined)
    expect(serviceOfPod(services, "agent-q8w9e")?.name).toBe("agent")
  })
})

describe("a replica's last restart", () => {
  const stopped = (name: string, exitCode: number, finishedAt: string, reason = "Error") => ({
    name,
    ready: true,
    restarts: 1,
    lastTermination: { exitCode, reason, finishedAt },
  })

  test("is the latest stop of its containers, a clean one too", () => {
    const replica = pod({
      name: "web-0",
      containerStatuses: [
        stopped("app", 137, "2026-11-29T08:00:00Z", "OOMKilled"),
        stopped("sidecar", 0, "2026-11-29T09:00:00Z", "Completed"),
      ],
    })
    expect(lastStop(replica)).toEqual({
      container: "sidecar",
      code: 0,
      reason: "Completed",
      finished: "2026-11-29T09:00:00Z",
    })
    expect(lastStop(pod({ name: "web-1" }))).toBeUndefined()
  })
})

test("the logs of a replica include the containers that run before the app", () => {
  const init = { name: "migrate", init: true, ready: false, restarts: 3 }
  expect(
    logContainers(pod({ name: "web-0", containers: ["app"], containerStatuses: [init] }), ["web"]),
  ).toEqual(["app", "migrate"])
  expect(logContainers(pod({ name: "web-1", containers: [] }), ["web"])).toEqual(["web"])
})

describe("whether a terminal can open in a replica", () => {
  const status = { name: "app", ready: false, restarts: 3 }
  test("follows its containers, not the pod's phase", () => {
    const crashing = { name: "w", ready: false, phase: "Running" }
    const waiting = { ...status, waiting: { reason: "CrashLoopBackOff" } }
    expect(podRuns(pod({ ...crashing, containerStatuses: [waiting] }))).toBe(false)
    expect(podRuns(pod({ ...crashing, containerStatuses: [status] }))).toBe(true)
    expect(podRuns(pod({ ...crashing, phase: "Pending", containerStatuses: [status] }))).toBe(false)
  })
})

describe("an image reference", () => {
  const DIGEST = `sha256:${"0123456789abcdef".repeat(4)}`

  test("drops the registry host and keeps the path and tag", () => {
    expect(imageParts("registry.example.com:5000/team-a/web:main-1795667530-a2e57e2")).toEqual({
      repository: "team-a/web",
      tag: "main-1795667530-a2e57e2",
      digest: undefined,
    })
  })

  test("keeps a Docker Hub path, which has no host", () => {
    expect(imageParts("library/nginx:1.27")).toMatchObject({
      repository: "library/nginx",
      tag: "1.27",
    })
    expect(imageParts("nginx")).toMatchObject({ repository: "nginx", tag: undefined })
  })

  test("reads a tag and a digest together", () => {
    expect(imageParts(`localhost/team-a/web:main-1@${DIGEST}`)).toEqual({
      repository: "team-a/web",
      tag: "main-1",
      digest: "0123456789abcdef".repeat(4),
    })
  })

  test("prefers the tag, then a short digest, then latest", () => {
    expect(imageTag(`r.example.com/web:main-1@${DIGEST}`)).toBe("main-1")
    expect(imageTag(`r.example.com/web@${DIGEST}`)).toBe("0123456789ab")
    expect(imageTag("r.example.com:5000/web")).toBe("latest")
  })
})

test("service titles prefer a saved name, then the app label, then the workload name", () => {
  const workload = { name: "service-abc" }
  const labeled = { ...workload, appName: "cache" }
  expect(serviceTitle(workload)).toBe("service-abc")
  expect(serviceTitle(labeled)).toBe("cache")
  expect(serviceTitle({ ...labeled, displayName: "Session cache" })).toBe("Session cache")
})

describe("the run with the error", () => {
  const ended = { exitCode: 1, reason: "Error" }
  const crashing = (status: Parameters<typeof containerStatus>[0]) =>
    pod({
      name: "worker-1",
      cause: "crashing",
      containerStatuses: [containerStatus({ name: "worker", ...status })],
    })

  test("is the one before the restart while a replica keeps crashing", () => {
    expect(failedBefore(crashing({ lastTermination: ended }), "worker")).toBe(true)
  })

  test("is the current one when that has just ended", () => {
    const status = { lastTermination: ended, terminated: ended }
    expect(failedBefore(crashing(status), "worker")).toBe(false)
  })

  test("is the current one for a replica that restarted once and runs", () => {
    const restarted = { ...crashing({ lastTermination: ended }), cause: undefined }
    expect(failedBefore(restarted, "worker")).toBe(false)
  })

  test("is the current one for a healthy container beside the one that crashes", () => {
    const at = (finishedAt: string) => ({ lastTermination: { ...ended, finishedAt } })
    const both = pod({
      name: "worker-1",
      cause: "crashing",
      containerStatuses: [
        containerStatus({ name: "worker", ...at("2026-10-26T08:00:00Z") }),
        containerStatus({ name: "proxy", ...at("2026-10-26T08:59:00Z") }),
      ],
    })
    expect(failedBefore(both, "worker")).toBe(false)
    expect(failedBefore(both, "proxy")).toBe(true)
  })
})
