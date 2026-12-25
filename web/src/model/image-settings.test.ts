import { expect, test } from "bun:test"

import {
  imageChanges,
  imageSettings,
  joinImage,
  loginComplete,
  registryOf,
  registrySecrets,
  splitImage,
  tagStart,
  typedAfter,
} from "@/model/image-settings"
import { pullSecretsOf, pullSecretsYaml } from "@/model/pull-secrets"

const workload = { kind: "Deployment", name: "web" } as const
const address = { name: "web", group: "apps", version: "v1", resource: "deployments" }
const before = {
  containers: [
    { name: "web", image: "ghcr.io/acme/web:1" },
    { name: "proxy", image: "nginx:1.29" },
  ],
  secrets: ["team"],
}
const same = { web: "ghcr.io/acme/web:1", proxy: "nginx:1.29" }
const kept = [{ secret: "team" }]
const typed = { server: " ghcr.io ", username: "né", password: "tökén" }

const specOf = (change: unknown) => JSON.parse((change as { yaml: string }).yaml).spec

test("reads the containers and pull Secrets of a Deployment and a CronJob", () => {
  const pod = `spec: {containers: [{name: web, image: "nginx:1"}], imagePullSecrets: [{name: team}]}`
  const read = { containers: [{ name: "web", image: "nginx:1" }], secrets: ["team"] }
  expect(imageSettings(`spec: {template: {${pod}}}`, "Deployment")).toEqual(read)
  expect(imageSettings(`spec: {jobTemplate: {spec: {template: {${pod}}}}}`, "CronJob")).toEqual(
    read,
  )
  expect(imageSettings("spec: {}", "Deployment")).toBeUndefined()
})

test.each([
  ["nginx:1.29", "1.29"],
  ["registry.example.com:5000/a/b:v2", "v2"],
  ["registry.example.com:5000/a/b", ""],
  ["nginx:1@sha256:abc", "1@sha256:abc"],
  ["nginx@sha256:abc", "@sha256:abc"],
])("the tag of %s is selected to type over", (image, tag) => {
  expect(image.slice(tagStart(image))).toBe(tag)
})

test("a login starts with the registry the image names", () => {
  expect(registryOf("ghcr.io/acme/web:1")).toBe("ghcr.io")
  expect(registryOf("nginx")).toBe("docker.io")
})

test("only Secrets that hold registry logins are offered", () => {
  expect(
    registrySecrets([
      { name: "a", keys: [".dockerconfigjson"] },
      { name: "b", keys: ["password"] },
      { name: "c", keys: [".dockercfg"] },
    ] as Parameters<typeof registrySecrets>[0]),
  ).toEqual(["a", "c"])
})

test("a login needs all three of its fields", () => {
  expect(loginComplete({ secret: "team" })).toBe(true)
  expect(loginComplete(typed)).toBe(true)
  expect(loginComplete({ ...typed, password: " " })).toBe(false)
})

test("a new version changes only that container's image", () => {
  const images = { ...same, web: "ghcr.io/acme/web:2" }
  expect(imageChanges(workload, address, before, same, kept, [])).toEqual([])
  expect(imageChanges(workload, address, before, images, kept, [])).toEqual([
    { op: "image", workload, container: "web", image: "ghcr.io/acme/web:2" },
  ])
})

test("an image typed while another one is applied is still to save", () => {
  const applied = { web: "ghcr.io/acme/web:2", proxy: "nginx:1.29" }
  expect(typedAfter({ web: "ghcr.io/acme/web:2" }, applied)).toEqual({})
  expect(typedAfter({ web: "ghcr.io/acme/web:3" }, applied)).toEqual({ web: "ghcr.io/acme/web:3" })
})

test("typed logins become Secrets under free names, beside the logins that stay", () => {
  const names = ["web-registry"]
  const [first, second, edit] = imageChanges(
    workload,
    address,
    before,
    same,
    [...kept, typed, typed],
    names,
  )
  expect(first).toMatchObject({ op: "create", object: { metadata: { name: "web-registry-2" } } })
  expect(second).toMatchObject({ op: "create", object: { metadata: { name: "web-registry-3" } } })
  expect(specOf(edit).template.spec.imagePullSecrets).toEqual([
    { name: "team" },
    { name: "web-registry-2" },
    { name: "web-registry-3" },
  ])
  const { stringData } = JSON.parse(JSON.stringify(first)).object
  const { auths } = JSON.parse(stringData[".dockerconfigjson"])
  expect(Buffer.from(auths["ghcr.io"].auth, "base64").toString()).toBe("né:tökén")
})

test("no logins clears the references of a Deployment and of a CronJob's template", () => {
  const [edit] = imageChanges(workload, address, before, same, [], [])
  expect(specOf(edit)).toEqual({ template: { spec: { imagePullSecrets: null } } })
  const [task] = imageChanges({ kind: "CronJob", name: "web" }, address, before, same, [], [])
  expect(specOf(task)).toEqual({
    jobTemplate: { spec: { template: { spec: { imagePullSecrets: null } } } },
  })
})

test("a review reads back the logins an edit sets, and nothing from another edit", () => {
  for (const kind of ["Deployment", "CronJob"]) {
    expect(pullSecretsOf(pullSecretsYaml(kind, ["a", "b"]))).toEqual(["a", "b"])
    expect(pullSecretsOf(pullSecretsYaml(kind, []))).toEqual([])
  }
  expect(pullSecretsOf('{"spec":{"replicas":2}}')).toBeUndefined()
  expect(pullSecretsOf("spec:\n  replicas: 2")).toBeUndefined()
})

test("an image splits into its name and version, and joins back to the same reference", () => {
  const digest = `sha256:${"a".repeat(64)}`
  for (const [image, name, version] of [
    ["nginx", "nginx", ""],
    ["localhost:5000/web", "localhost:5000/web", ""],
    ["localhost:5000/web:1.2", "localhost:5000/web", "1.2"],
    [`nginx@${digest}`, "nginx", digest],
    [`nginx:1@${digest}`, "nginx", `1@${digest}`],
  ] as const) {
    expect(splitImage(image)).toEqual({ name, version })
    expect(joinImage(name, version)).toBe(image)
  }
})

test("an image typed with its own tag keeps it", () => {
  expect(joinImage("redis:8", "7")).toBe("redis:8")
})

test("a version without an image is no image yet", () => {
  expect(joinImage("", "7")).toBe("")
})
