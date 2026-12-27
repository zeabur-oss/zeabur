import { describe, expect, test } from "bun:test"

import { holderOf, keyOn, writingAt } from "@/model/yaml-place"

const deployment = `kind: Deployment
spec:
  replicas: 2
  template:
    spec:
      containers:
      - name: web
        env:
          # where the orders are
          - name: DATABASE_URL
            valueFrom:
              secretKeyRef:
                name: orders-app
                key: uri
          - name: MODE
            value: live
        readinessProbe:
          httpGet:
            path: /healthz
          periodSeconds: 10
`.split("\n")

const at = (written: string) => {
  const index = deployment.findIndex((line) => line.includes(written))
  const line = deployment[index] ?? ""
  return holderOf(deployment, index, line.search(/[^\s-]/))
}

describe("the place of a line in YAML", () => {
  test("a field knows the mapping that holds it and the fields beside it", () => {
    expect(at("periodSeconds")).toEqual({
      path: ["spec", "template", "spec", "containers", null, "readinessProbe"],
      keys: ["httpGet"],
    })
  })

  test("the first field of a list's item sits beside the item's other fields", () => {
    expect(at("name: DATABASE_URL")).toEqual({
      path: ["spec", "template", "spec", "containers", null, "env", null],
      keys: ["valueFrom"],
    })
  })

  test("a list may start at the column of the key that holds it", () => {
    expect(at("env:").path).toEqual(["spec", "template", "spec", "containers", null])
    expect(at("env:").keys.toSorted()).toEqual(["name", "readinessProbe"])
  })

  test("a line still empty belongs to the mapping at the cursor's column", () => {
    const typing = [...deployment.slice(0, -1), "          "]
    expect(holderOf(typing, typing.length - 1, 10)).toEqual({
      path: ["spec", "template", "spec", "containers", null, "readinessProbe"],
      keys: ["periodSeconds", "httpGet"],
    })
    expect(holderOf(["kind: Service", ""], 1, 0)).toEqual({ path: [], keys: ["kind"] })
  })
})

describe("what is being written", () => {
  test("a name, or the value of a field", () => {
    expect(writingAt("    perio", 9)).toEqual({ type: "key", from: 4, text: "perio" })
    expect(writingAt("  - na", 6)).toEqual({ type: "key", from: 4, text: "na" })
    expect(writingAt("  - imagePullPolicy: Alw", 24)).toEqual({
      type: "value",
      from: 21,
      text: "Alw",
      key: "imagePullPolicy",
      keyFrom: 4,
    })
  })

  test("nothing inside a comment", () => {
    expect(writingAt("  # per", 7)).toBeUndefined()
    expect(writingAt("port: 80 # ht", 13)).toBeUndefined()
  })

  test("the key of a line, without its quotes", () => {
    expect(keyOn('  "app.example/name": web')).toEqual({ key: "app.example/name", from: 2 })
    expect(keyOn("  - plain text")).toBeUndefined()
  })
})
