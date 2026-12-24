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

  test("what this tab does to a component is its state", () => {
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
          ["keel", { action: "install", state: "running" }],
          ["reloader", { action: "remove", state: "running" }],
          ["moco", { action: "install", state: "stopped" }],
        ],
      ),
    ).toEqual([
      ["moco", "installFailed", "fail"],
      ["keel", "installing", "progress"],
      ["reloader", "removing", "progress"],
    ])
  })

  const operator = (patch: Partial<Schemas.Installation> = {}) => [
    capability(
      "observability-operator",
      ["victoria-metrics-operator"],
      [installation("victoria-metrics-operator", patch)],
    ),
    capability("metrics", ["victoria-metrics"], [installation("victoria-metrics")]),
  ]
  const ids = (health: Schemas.ComponentHealth[], capabilities = operator()) =>
    words(capabilities, health).map(([id]) => id)

  test("a component that others install has a row only when it needs someone or is alone", () => {
    expect(ids([{ component: "victoria-metrics-operator" }])).toEqual(["victoria-metrics"])
    expect(ids([{ component: "victoria-metrics-operator", down }])).toEqual([
      "victoria-metrics-operator",
      "victoria-metrics",
    ])
    expect(ids([], operator().slice(0, 1))).toEqual(["victoria-metrics-operator"])
  })
})

test("the components to install are listed by purpose, without what others install", () => {
  const entries = entriesOf(
    [
      capability("observability-operator", ["victoria-metrics-operator"]),
      capability("volume-backup", ["velero", "k8up"], [installation("velero")]),
      capability("ingress", ["traefik"]),
      capability("something-new", ["new"]),
    ],
    [],
    new Map(),
  )
  expect(installableOf(entries).map((g) => [g.key, g.items.map((e) => e.component.id)])).toEqual([
    ["network", ["traefik"]],
    ["backup", ["k8up"]],
    ["other", ["new"]],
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
