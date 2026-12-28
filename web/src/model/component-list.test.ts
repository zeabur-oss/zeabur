import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { entriesOf, idleMemory, installableOf, installedOf, type Job } from "@/model/component-list"

const component = (id: string, idle?: number) =>
  ({
    id,
    displayName: id,
    memory: idle === undefined ? undefined : { idle: { memoryBytes: idle }, totalBytes: idle },
  }) as Schemas.Component

const installation = (id: string, patch: Partial<Schemas.Installation> = {}) =>
  ({ component: id, running: true, source: "zeabur", ...patch }) as Schemas.Installation

const capability = (name: string, ids: string[], installations: Schemas.Installation[] = []) =>
  ({ name, components: ids.map((id) => component(id, 100)), installations }) as Schemas.Capability

const words = (
  capabilities: Schemas.Capability[],
  health?: Schemas.ComponentHealth[],
  jobs: [string, Job][] = [],
) =>
  installedOf(entriesOf(capabilities, health, new Map(jobs))).map((e) => [
    e.component.id,
    e.installed.word,
    e.installed.health,
  ])

describe("the installed components", () => {
  const down = { kind: "Deployment", name: "keel" } as Schemas.ObjectReference

  test("a failure comes first, then a decision, then an update", () => {
    const capabilities = [
      capability("ingress", ["traefik"], [installation("traefik")]),
      capability(
        "certificates",
        ["cert-manager"],
        [installation("cert-manager", { version: "1", tested: "2", upgrade: "behind-minor" })],
      ),
      capability("databases", ["moco"], [installation("moco", { unstarted: ["crds"] })]),
      capability("image-updates", ["keel"], [installation("keel")]),
    ]
    const health = [
      { component: "traefik" },
      { component: "cert-manager" },
      { component: "keel", down },
    ]
    expect(words(capabilities, health)).toEqual([
      ["keel", "down", "fail"],
      ["moco", "incomplete", "warn"],
      ["cert-manager", "update", "ok"],
      ["traefik", "running", "ok"],
    ])
  })

  test("a component without a known health is installed, not running", () => {
    const capabilities = [
      capability("metrics", ["victoria-metrics"], [installation("victoria-metrics")]),
    ]
    expect(words(capabilities, [])).toEqual([["victoria-metrics", "installed", "idle"]])
    expect(words(capabilities)).toEqual([["victoria-metrics", "installed", "idle"]])
  })

  test("CRDs that a removal left are not an installed component", () => {
    const left = installation("moco", { running: false, source: "other" })
    expect(words([capability("databases", ["moco"], [left])], [])).toEqual([])
  })

  test("a refused plan leaves the installation unread even when its workloads are healthy", () => {
    const capabilities = [capability("image-updates", ["keel"], [installation("keel")])]
    expect(words(capabilities, [{ component: "keel" }], [["keel", "unread"]])).toEqual([
      ["keel", "unread", "warn"],
    ])
  })

  test("the observed verdict survives a drawer close", () => {
    const capabilities = [
      capability("image-updates", ["keel"]),
      capability("config-reload", ["reloader"], [installation("reloader")]),
      capability("databases", ["moco"]),
    ]
    expect(
      words(
        capabilities,
        [{ component: "reloader" }],
        [
          ["keel", { action: "install", verdict: "running" }],
          ["reloader", { action: "remove", verdict: "running" }],
          ["moco", { action: "install", verdict: "failed" }],
        ],
      ),
    ).toEqual([
      ["moco", "installFailed", "fail"],
      ["keel", "installing", "progress"],
      ["reloader", "removing", "progress"],
    ])
  })
})

test("the components to install are listed by name, without the installed ones", () => {
  const entries = entriesOf(
    [
      capability("volume-backup", ["velero", "k8up"], [installation("velero")]),
      capability("ingress", ["traefik"]),
      capability("databases", ["CloudNativePG"]),
    ],
    [],
    new Map(),
  )
  expect(installableOf(entries).map((e) => e.component.id)).toEqual([
    "CloudNativePG",
    "k8up",
    "traefik",
  ])
})

test("a component without a measurement adds nothing to the idle memory", () => {
  const entries = entriesOf(
    [{ ...capability("metrics", []), components: [component("a", 50), component("b")] }],
    [],
    new Map(),
  )
  expect(idleMemory(entries)).toBe(50)
})

test("a removal receipt cannot put a component back in the installed list", () => {
  const empty = [capability("metrics", ["keel"])]
  expect(words(empty, [], [["keel", { action: "remove", verdict: "done" }]])).toEqual([])
})

test("a completed install supersedes the old incomplete state until capabilities refresh", () => {
  const old = installation("keel", { unstarted: ["keel/chart"] })
  expect(
    words(
      [capability("metrics", ["keel"], [old])],
      [],
      [["keel", { action: "install", verdict: "done" }]],
    ),
  ).toEqual([["keel", "installed", "idle"]])
})

test("a completed install still shows that its workload stopped later", () => {
  const down = { kind: "Deployment", name: "keel" } as Schemas.ObjectReference
  const list = [capability("metrics", ["keel"], [installation("keel")])]
  const done: [string, Job][] = [["keel", { action: "install", verdict: "done" }]]
  expect(words(list, [{ component: "keel", down }], done)).toEqual([["keel", "down", "fail"]])
  expect(words(list, [{ component: "keel" }], done)).toEqual([["keel", "running", "ok"]])
})
