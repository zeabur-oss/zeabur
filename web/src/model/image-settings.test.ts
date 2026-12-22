import { expect, test } from "bun:test"

import { imageChanges, imageSettings, secretNames } from "@/model/image-settings"

const workload = { kind: "Deployment", name: "web" } as const
const address = { name: "web", group: "apps", version: "v1", resource: "deployments" }
const containers = [
  { name: "app", image: "app:1" },
  { name: "proxy", image: "proxy:1" },
]
const before = { containers, secrets: ["old", "shared"] }
const spec = {
  template: {
    spec: {
      containers,
      initContainers: [{ name: "init", image: "busybox" }],
      imagePullSecrets: [{ name: "old" }, { name: "shared" }],
    },
  },
}
const updated = [{ name: "app", image: "app:2" }, ...containers.slice(1)]

test("reading a workload preserves both pull Secrets and ignores init containers", () => {
  expect(imageSettings(JSON.stringify({ spec }), "Deployment")).toEqual(before)
  expect(imageChanges(workload, address, before, before)).toEqual([])
  expect(imageSettings("spec: {}", "Deployment")).toBeUndefined()
})
test("an image alone only patches the named container", () => {
  expect(imageChanges(workload, address, before, { ...before, containers: updated })).toEqual([
    { op: "image", workload, container: "app", image: "app:2" },
  ])
})
test("a combined plan edits only the Secret references before patching images", () => {
  const changes = imageChanges(workload, address, before, {
    containers: updated,
    secrets: ["new", "shared"],
  })
  expect(changes).toEqual([
    {
      op: "edit",
      resource: { group: "apps", version: "v1", resource: "deployments" },
      name: "web",
      specOnly: true,
      yaml: JSON.stringify({
        spec: { template: { spec: { imagePullSecrets: [{ name: "new" }, { name: "shared" }] } } },
      }),
    },
    { op: "image", workload, container: "app", image: "app:2" },
  ])
})
test("a scheduled service clears only its job template's references", () => {
  const cron = { kind: "CronJob", name: "web" } as const
  expect(imageSettings(JSON.stringify({ spec: { jobTemplate: { spec } } }), cron.kind)).toEqual(
    before,
  )
  const changes = imageChanges(cron, { ...address, group: "batch", resource: "cronjobs" }, before, {
    containers,
    secrets: [],
  })
  expect(changes).toHaveLength(1)
  expect(changes[0]).toMatchObject({
    op: "edit",
    yaml: JSON.stringify({
      spec: { jobTemplate: { spec: { template: { spec: { imagePullSecrets: null } } } } },
    }),
  })
})
test("empty input clears references, malformed and duplicate names block review", () => {
  expect(secretNames(" ")).toEqual([])
  expect(secretNames("a, b.c-d")).toEqual(["a", "b.c-d"])
  for (const text of ["a,a", "a,", "a..b", "A", "-name", "a".repeat(254)])
    expect(secretNames(text)).toBeUndefined()
})
