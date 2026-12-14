import { expect, test } from "bun:test"
import { parseDocument } from "yaml"
import { editableFields } from "./template-objects"

test("WordPress and MariaDB use their own storage paths", () => {
  const paths = (kind: string) =>
    editableFields(parseDocument("kind: " + kind)).map((f) => f.path.join("."))
  expect(paths("PersistentVolumeClaim")).toContain("spec.storageClassName")
  expect(paths("MariaDB")).toContain("spec.storage.storageClassName")
})

test("a StatefulSet offers each container, claim and scheduling field", () => {
  const doc = parseDocument(`apiVersion: apps/v1
kind: StatefulSet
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

test("a CronJob offers the containers of its Job template", () => {
  const doc = parseDocument(`apiVersion: batch/v1
kind: CronJob
spec:
  jobTemplate:
    spec:
      template:
        spec:
          containers: [{name: run}]`)
  const paths = editableFields(doc).map((f) => f.path.join("."))
  expect(paths).toContain("spec.jobTemplate.spec.template.spec.containers.0.resources.requests.cpu")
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
