import { expect, test } from "bun:test"

import {
  imageChanges,
  imageSettings,
  imageVersion,
  withVersion,
  registrySecrets,
  createLogin,
} from "@/model/image-settings"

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
test("version changes keep the registry port and leave an implicit latest alone", () => {
  expect(withVersion("registry.test:5000/app:1", "2")).toBe("registry.test:5000/app:2")
  expect(withVersion("nginx", "latest")).toBe("nginx")
  expect(imageVersion("repo/app:1@sha256:abcdef").pinned).toBe(true)
})
test("only registry keys are offered as logins", () => {
  expect(
    registrySecrets([
      { name: "public", keys: ["user"] },
      { name: "new", keys: [".dockerconfigjson"] },
      { name: "old", keys: [".dockercfg"] },
    ]),
  ).toEqual(["new", "old"])
})
test("save a registry login as a new Secret for the selected host", () => {
  const login = { server: "ghcr.io", username: "user", password: "secret" }
  expect(createLogin("web-registry", login)).toMatchObject({
    op: "create",
    object: {
      metadata: { name: "web-registry" },
      type: "kubernetes.io/dockerconfigjson",
      stringData: {
        ".dockerconfigjson": JSON.stringify({
          auths: { "ghcr.io": { username: "user", password: "secret", auth: btoa("user:secret") } },
        }),
      },
    },
  })
})
