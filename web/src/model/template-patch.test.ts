import { expect, test } from "bun:test"
import { parse, stringify } from "yaml"
import { unzipSync, strFromU8 } from "fflate"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { renderDraft } from "./template-draft"
import { archive } from "./template-export"
import { applyOperations, operations } from "./template-patch"

const key = "apps/v1/Deployment/read.er"
const base = `apiVersion: apps/v1
kind: Deployment
metadata:
  name: read.er
  labels:
    example.org/a~b: old
spec:
  replicas: 1
  template:
    spec:
      containers:
        - name: app
          image: old
        - name: sidecar
          image: helper
`
const t = translator(en)
const path = "/spec/template/spec/containers/0"
test("an edit in a named list tests its identity before replacing a field", () => {
  const text = base.replace("image: old", "image: new")
  const patch = operations(base, text)
  expect(patch).toEqual([
    { op: "test", path: path + "/name", value: "app" },
    { op: "replace", path: path + "/image", value: "new" },
  ])
  expect(parse(applyOperations(base, stringify(patch)).text)).toEqual(parse(text))
  expect(() => applyOperations(base.replace("name: app", "name: web"), stringify(patch))).toThrow()
  expect(() => applyOperations(base, stringify(patch.slice(1)))).toThrow()
})
test("patches escape pointer tokens and preserve boolean, zero, null and deleted keys", () => {
  const text = base
    .replace("a~b: old", "a~b: updated")
    .replace("replicas: 1", "replicas: 0\n  paused: false\n  extra: null")
    .replace("          image: helper", "")
  const patch = operations(base, text)
  expect(patch[0].path).toEqual("/metadata/labels/example.org~1a~0b")
  expect(parse(applyOperations(base, stringify(patch)).text)).toEqual(parse(text))
})
test("a fixed value equal to the base survives unrelated YAML edits", () => {
  const pins = ["/spec/replicas"]
  const patch = operations(base, base, pins)
  expect(applyOperations(base, stringify(patch)).pins).toEqual(pins)
  const draft = renderDraft(
    { [key]: base },
    { [key]: { base, text: base.replace("image: old", "image: new"), pins } },
    t,
  )
  expect(JSON.parse(draft.patches[key])).toContainEqual({ op: "replace", path: pins[0], value: 1 })
  expect(operations(base, base)).toEqual([])
})
test("a pin cannot move to another container on a refreshed preview", () => {
  const draft = renderDraft(
    { [key]: base.replace("name: app", "name: web") },
    { [key]: { base, text: base, pins: [path + "/image"] } },
    t,
  )
  expect(draft.conflicts).toEqual([key])
  expect(() => archive(draft)).toThrow()
})
test("the portable overlay uses the very same operations as the plan", () => {
  const draft = renderDraft(
    { [key]: base },
    { [key]: { base, text: base.replace("replicas: 1", "replicas: 2") } },
    t,
  )
  const files = unzipSync(archive(draft))
  expect(strFromU8(files["base/object-1.yaml"])).toBe(base)
  const config = parse(strFromU8(files["overlay/kustomization.yaml"]))
  expect(config.patches[0].target.name).toBe("read\\.er")
  expect(JSON.parse(strFromU8(files["overlay/" + config.patches[0].path]))).toEqual(
    JSON.parse(draft.patches[key]),
  )
})
test("a rendered Secret blocks the entire download", () => {
  expect(() => archive(renderDraft({ "v1/Secret/key": "kind: Secret" }, {}, t))).toThrow()
})
test("patches do not traverse prototypes or introduce operations that cannot round trip", () => {
  for (const patch of [
    [{ op: "add", path: "/__proto__/bad", value: 1 }],
    [{ op: "copy", from: "/spec", path: "/extra" }],
    [{ op: "test", path: "/spec/replicas", value: 9 }],
  ]) {
    expect(() => applyOperations(base, stringify(patch))).toThrow()
  }
})

test("pinning a default survives a new base that changes the same scalar", () => {
  const draft = renderDraft(
    { [key]: base.replace("replicas: 1", "replicas: 2") },
    { [key]: { base, text: base, pins: ["/spec/replicas"] } },
    t,
  )
  expect(draft.conflicts).toEqual([])
  expect(parse(draft.edits[key]).spec.replicas).toBe(1)
  expect(JSON.parse(draft.patches[key])).toEqual([
    { op: "replace", path: "/spec/replicas", value: 1 },
  ])
})
