import { expect, test } from "bun:test"
import { parseDocument } from "yaml"

import { readYaml } from "@/lib/yaml"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { renderDraft, yamlProblem } from "./template-draft"

const t = translator(en)
const app = "apps/v1/Deployment/wordpress"
const volume = "v1/PersistentVolumeClaim/wordpress-data"
const db = "k8s.mariadb.com/v1alpha1/MariaDB/mariadb"
const pod = `apiVersion: apps/v1
kind: Deployment
spec:
  template:
    spec:
      volumes:
      - persistentVolumeClaim: {claimName: wordpress-data}
`
const disk = `apiVersion: v1
kind: PersistentVolumeClaim
metadata:
  name: wordpress-data
  annotations:
    templates.zeabur.com/revision: v1
    owner: old
spec:
  storageClassName: standard
  resources: {requests: {storage: 10Gi}}
`
const data = "kind: MariaDB\nspec:\n  storage: {size: 10Gi}\n"
test("the service lists only its own claims, leaving other objects accessible by key", () => {
  const objects = {
    [app]: pod,
    [volume]: disk,
    [db]: data,
    "v1/ConfigMap/wordpress": "kind: ConfigMap",
  }
  const draft = renderDraft(objects, {}, t)
  expect(draft.services).toEqual([
    { title: "wordpress", keys: [app, volume] },
    { title: "mariadb", keys: [db] },
  ])
  expect(draft.objects).toEqual(objects)
})
test("a shared claim appears once independently of either workload", () => {
  const other = "apps/v1/Deployment/worker"
  const groups = renderDraft({ [app]: pod, [other]: pod, [volume]: disk }, {}, t).services
  expect(groups.map((s) => s.keys)).toEqual([[app], [other], [volume]])
})
test("the summary includes storage size and class, including a database operator's size", () => {
  const draft = renderDraft(
    { [volume]: disk, [db]: data },
    {
      [volume]: {
        base: disk,
        text: disk.replace("standard", "local-path").replace("10Gi", "20Gi"),
      },
      [db]: { base: data, text: data.replace("10Gi", "30Gi") },
    },
    t,
  )
  expect(draft.notes[volume].join(" ")).toContain("standard → local-path")
  expect(draft.notes[volume].join(" ")).toContain("10Gi → 20Gi")
  expect(draft.notes[db].join(" ")).toContain("10Gi → 30Gi")
})
test("re-rendering merges disjoint changes and preserves deletions", () => {
  const edit = disk
    .replace("standard", "local-path")
    .replace("  resources: {requests: {storage: 10Gi}}\n", "")
  const result = renderDraft(
    { [volume]: disk.replace("owner: old", "owner: new") },
    { [volume]: { base: disk, text: edit } },
    t,
  ).edits[volume]
  expect(result).toContain("owner: new")
  expect(result).toContain("local-path")
  expect(result).not.toContain("resources")
})
test("conflicting values, renamed objects and reordered arrays do not silently reuse old YAML", () => {
  const edits = { [volume]: { base: disk, text: disk.replace("10Gi", "20Gi") } }
  for (const objects of [{ [volume]: disk.replace("10Gi", "40Gi") }, {}] as Record<
    string,
    string
  >[]) {
    const draft = renderDraft(objects, edits, t)
    expect(draft.conflicts).toEqual([volume])
    expect(draft.edits).toEqual({})
  }
  expect(
    renderDraft(
      { [app]: "items: [b,a]" },
      { [app]: { base: "items: [a,b]", text: "items: [c,b]" } },
      t,
    ).conflicts,
  ).toEqual([app])
})
test("keep protected fields and accept arbitrary edits to other YAML", () => {
  expect(yamlProblem(disk, disk.replace("wordpress-data", "x"), t)).toBeTruthy()
  expect(yamlProblem(disk, disk.replace("revision: v1", "revision: v2"), t)).toBeTruthy()
  expect(yamlProblem(disk, "kind: [", t)).toBeTruthy()
  expect(yamlProblem(disk, disk.replace("owner: old", "owner: new"), t)).toBeUndefined()
  expect(parseDocument(disk).errors).toEqual([])
})

test("an unrelated input changing a container does not erase its CPU edits", () => {
  const base = "containers: [{name: api, cpu: 1, email: old}]"
  const override = { [app]: { base, text: base.replace("cpu: 1", "cpu: 2") } }
  const next = renderDraft({ [app]: base.replace("email: old", "email: new") }, override, t)
  const result = parseDocument(next.edits[app])
  expect(result.getIn(["containers", 0, "cpu"])).toBe(2)
  expect(result.getIn(["containers", 0, "email"])).toBe("new")
  const replaced = renderDraft({ [app]: base.replace("name: api", "name: db") }, override, t)
  expect(replaced.conflicts).toEqual([app])
})

test("an edit below a key that looks like a number survives a re-render", () => {
  const base = "config: {8080: old, host: first}"
  const overrides = { [app]: { base, text: base.replace("old", "custom") } }
  const next = renderDraft({ [app]: base.replace("first", "second") }, overrides, t)
  expect(next.conflicts).toEqual([])
  expect(readYaml(next.edits[app] ?? "")).toEqual({ config: { "8080": "custom", host: "second" } })
})
