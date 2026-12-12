import { expect, test } from "bun:test"
import { parseDocument } from "yaml"
import { editableFields, storageEdits } from "./template-objects"

test("WordPress and MariaDB use their own storage paths", () => {
  const paths = (kind: string) =>
    editableFields(parseDocument("kind: " + kind)).map((f) => f.path.join("."))
  expect(paths("PersistentVolumeClaim")).toContain("spec.storageClassName")
  expect(paths("MariaDB")).toContain("spec.storage.storageClassName")
})

test("a StatefulSet offers each container, claim and scheduling field", () => {
  const doc = parseDocument(`kind: StatefulSet
spec:
  template:
    spec:
      containers: [{name: app}, {name: metrics}]
  volumeClaimTemplates: [{metadata: {name: data}}, {metadata: {name: logs}}]`)
  const paths = editableFields(doc).map((f) => f.path.join("."))
  expect(paths).toContain("spec.replicas")
  expect(paths).toContain("spec.template.spec.containers.1.resources.limits.cpu")
  expect(paths).toContain("spec.volumeClaimTemplates.1.spec.storageClassName")
  expect(paths).toContain("spec.template.spec.nodeSelector")
  expect(paths).toContain("spec.template.spec.tolerations")
})

test("the review only lists changed storage classes", () => {
  const claim = "kind: PersistentVolumeClaim\nspec:\n  storageClassName: standard"
  expect(storageEdits(claim, claim)).toEqual([])
  expect(storageEdits(claim, claim.replace("standard", "local-path"))).toMatchObject([
    { value: "local-path" },
  ])
  expect(storageEdits(claim, "kind: [")).toEqual([])
})

test("the resource editor distinguishes memory and CPU, requests and limits", () => {
  const fields = editableFields(parseDocument("kind: MariaDB"))
  expect(fields.find((f) => f.kind === "memoryRequest")?.path).toEqual([
    "spec",
    "resources",
    "requests",
    "memory",
  ])
  expect(fields.find((f) => f.kind === "cpuLimit")?.path).toEqual([
    "spec",
    "resources",
    "limits",
    "cpu",
  ])
})
