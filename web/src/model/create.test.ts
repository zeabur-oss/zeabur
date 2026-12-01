import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { check, documentsOf, inOrder, lineOf } from "@/model/create"
import { present } from "@/test/present"

const deployment = `apiVersion: apps/v1
kind: Deployment
metadata:
  name: api
spec:
  template:
    spec:
      containers:
        - name: api
          image: example/api:1
`
const service = `apiVersion: v1
kind: Service
metadata:
  name: "api"
  namespace: prod
spec:
  ports: [{port: 80}]
`

const creatable: Schemas.CreatableList = {
  items: [
    {
      group: "apps",
      version: "v1",
      resource: "deployments",
      kind: "Deployment",
      custom: false,
      access: "allowed",
    },
    {
      group: "",
      version: "v1",
      resource: "services",
      kind: "Service",
      custom: false,
      access: "allowed",
    },
    {
      group: "",
      version: "v1",
      resource: "secrets",
      kind: "Secret",
      custom: false,
      access: "denied",
    },
  ],
  clusterScoped: [{ group: "rbac.authorization.k8s.io", kind: "ClusterRole" }],
}

describe("documentsOf", () => {
  test("splits documents and names each field's line in the whole text", () => {
    const docs = documentsOf(`# objects\n---\n${deployment}---\n\n---\n${service}`)
    expect(docs.map((d) => [d.index, d.kind, d.name, d.line])).toEqual([
      [0, "Deployment", "api", 3],
      [1, "Service", "api", 16],
    ])
    expect(docs[1]?.namespace).toBe("prod")
    expect(lineOf(present(docs[0]), "spec.template.spec.containers[0].image")).toBe(12)
    expect(lineOf(present(docs[1]), "spec.ports[0].port")).toBe(22)
    expect(lineOf(present(docs[1]), "metadata.labels[app]")).toBe(18)
    expect(lineOf(present(docs[1]), "nothing.here")).toBe(16)
  })

  test("a document that does not read names its line", () => {
    const [doc] = documentsOf("apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: a\n   data: x\n")
    expect(doc?.error).toBeGreaterThanOrEqual(4)
  })
})

test("the documents are shown in the order the server answers, or as written", () => {
  const docs = documentsOf(
    `${deployment}---\n${service}---\napiVersion: v1\nkind: Secret\nmetadata:\n  name: s\n`,
  )
  expect(inOrder(docs, [2, 1, 0]).map((d) => d.kind)).toEqual(["Secret", "Service", "Deployment"])
  expect(inOrder(docs, undefined).map((d) => d.kind)).toEqual(["Deployment", "Service", "Secret"])
  expect(inOrder(docs, [0]).map((d) => d.kind)).toEqual(["Deployment", "Service", "Secret"])
})

test("check points at the kinds the person may not create, and leaves the rest to the server", () => {
  const text = [
    service,
    "apiVersion: rbac.authorization.k8s.io/v1\nkind: ClusterRole\nmetadata:\n  name: r\n",
    "apiVersion: v1\nkind: Secret\nmetadata:\n  name: s\n",
    deployment,
  ].join("---\n")
  const found = check(documentsOf(text), creatable)
  expect(found.map((f) => [f.kind, f.document, f.line])).toEqual([["Secret", 2, 15]])
})
