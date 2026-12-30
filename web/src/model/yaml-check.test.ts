import { describe, expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { problemWords } from "@/routes/objects/words"
import { documentsOf, lineOf } from "@/model/create"
import { fieldAt, valuesOf, type KindSchema } from "@/model/kind-schema"
import { checkYaml, correctionOf, isYamlWarning } from "@/model/yaml-check"
import { present } from "@/test/present"

import shared from "../../../fixtures/yaml.json" with { type: "json" }

const ref = (name: string, description?: string) => ({
  description,
  allOf: [{ $ref: `#/$defs/${name}` }],
})

const schema: KindSchema = {
  type: "object",
  required: ["spec"],
  properties: {
    apiVersion: { type: "string" },
    kind: { type: "string" },
    metadata: {
      type: "object",
      properties: {
        name: { type: "string" },
        labels: { type: "object", additionalProperties: { type: "string" } },
      },
    },
    spec: ref("PodSpec"),
  },
  $defs: {
    PodSpec: {
      type: "object",
      required: ["containers"],
      properties: {
        containers: { type: "array", items: { $ref: "#/$defs/Container" } },
        hostNetwork: { type: "boolean" },
      },
    },
    Container: {
      type: "object",
      required: ["name"],
      properties: {
        name: { type: "string" },
        image: { type: "string" },
        port: { "x-kubernetes-int-or-string": true },
        cpu: ref("io.k8s.apimachinery.pkg.api.resource.Quantity"),
        periodSeconds: { type: "integer", description: "How often to check." },
        failureThreshold: { type: "integer" },
        imagePullPolicy: { type: "string", enum: ["Always", "IfNotPresent", "Never"] },
        env: { type: "array", items: { $ref: "#/$defs/Variable" } },
        extra: { type: "object", "x-kubernetes-preserve-unknown-fields": true },
      },
    },
    Variable: {
      type: "object",
      properties: {
        name: { type: "string" },
        value: { type: "string" },
        secretKeyRef: ref("io.k8s.api.core.v1.SecretKeySelector", "The key of a Secret."),
      },
    },
    "io.k8s.api.core.v1.SecretKeySelector": {
      type: "object",
      description: "Selects a key.",
      required: ["key"],
      properties: {
        name: { type: "string" },
        key: { type: "string" },
        optional: { type: "boolean" },
      },
    },
    "io.k8s.apimachinery.pkg.api.resource.Quantity": { type: "string" },
  },
}

const deploymentSchema: KindSchema = {
  type: "object",
  properties: {
    apiVersion: { type: "string" },
    kind: { type: "string" },
    metadata: { type: "object", additionalProperties: true },
    spec: {
      type: "object",
      properties: {
        selector: { type: "object", additionalProperties: true },
        template: {
          type: "object",
          properties: {
            metadata: { type: "object", additionalProperties: true },
            spec: ref("PodSpec"),
          },
        },
      },
    },
  },
  $defs: schema.$defs,
}

const container = (...lines: string[]) =>
  [
    "kind: Pod",
    "spec:",
    "  containers:",
    "    - name: web",
    ...lines.map((l) => `      ${l}`),
  ].join("\n")
const check = (...lines: string[]) => checkYaml(container(...lines), schema)

describe("checking an object's YAML", () => {
  test("a right object has no problem", () => {
    expect(
      check(
        "port: http",
        "cpu: 1",
        "periodSeconds: 10",
        "imagePullPolicy: Always",
        "extra: { anything: { goes: true } }",
        "failureThreshold:",
      ),
    ).toEqual([])
  })

  test("YAML that cannot be read is marked at its line, before anything else", () => {
    const [problem, ...more] = checkYaml("kind: Pod\nspec:\n  containers: [\n", schema)
    expect(problem?.type).toBe("syntax")
    expect(more.every((p) => p.type === "syntax")).toBe(true)
    expect(checkYaml("a: b: c", undefined)[0]).toMatchObject({ type: "syntax", line: 1 })
  })

  test("a mistyped field names the one it is close to", () => {
    const text = container("periodSecond: 10")
    const problem = present(checkYaml(text, schema)[0])
    expect(problem).toMatchObject({
      type: "unknown",
      line: 5,
      field: "periodSecond",
      nearest: "periodSeconds",
    })
    expect(text.slice(problem.from, problem.to)).toBe("periodSecond")
    expect(correctionOf(problem)).toBe("periodSeconds")
  })

  // `crates/zeabur-api/tests/it/writes.rs` creates the same object.
  test("an unknown key is found on the line that the API names by its path", () => {
    const { yaml, path, line } = shared.unknownKey
    const problem = present(checkYaml(yaml, deploymentSchema)[0])
    expect(problem).toMatchObject({ type: "unknown", line })
    expect(problemWords(translator(en), problem)).toEqual({
      is: "imagePullPolcy isn't a field here",
      hint: "Did you mean imagePullPolicy?",
    })
    expect(lineOf(present(documentsOf(yaml)[0]), path)).toBe(line)
  })

  test("a value that kubectl reads as another type needs quotes", () => {
    const [problem] = checkYaml("metadata:\n  labels:\n    enabled: yes\nspec: {}\n", schema)
    expect(problem).toMatchObject({ type: "wrongType", line: 3, field: "enabled" })
    expect(problemWords(translator(en), present(problem)).hint).toBe(
      "Put the value in quotation marks",
    )
  })

  test("a field nothing is close to, or whose right name is already there, offers no correction", () => {
    expect(check("sidecar: true")[0]).toMatchObject({ type: "unknown", nearest: undefined })
    expect(check("periodSeconds: 5", "periodSecond: 10")[0]).toMatchObject({ nearest: undefined })
  })

  test("a missing required field is marked at the start of its mapping", () => {
    expect(checkYaml("kind: Pod\nspec:\n  containers:\n    - port: 80", schema)).toMatchObject([
      { type: "required", field: "name", line: 4 },
    ])
  })

  test("a value of the wrong type", () => {
    expect(check("periodSeconds: often")).toMatchObject([
      { type: "wrongType", field: "periodSeconds", expected: "integer" },
    ])
    expect(check("env:", "  - name: PORT", "    value: 3000")).toMatchObject([
      { type: "wrongType", field: "value", expected: "string", unquoted: true, line: 7 },
    ])
    expect(checkYaml("spec: []", schema)).toMatchObject([{ expected: "object", line: 1 }])
  })

  test("a value outside the allowed ones", () => {
    expect(check("imagePullPolicy: always")).toMatchObject([
      { type: "notAllowed", value: "always", nearest: "Always" },
    ])
  })

  test("a Secret the project does not have is a warning, unless it is optional or Secrets were not read", () => {
    const lines = ["env:", "  - secretKeyRef:", "      name: order-app", "      key: uri"]
    const names = { Secret: ["orders-app"] }
    const [problem] = checkYaml(container(...lines), schema, names)
    expect(problem).toMatchObject({
      type: "missingObject",
      kind: "Secret",
      name: "order-app",
      nearest: "orders-app",
      line: 7,
    })
    expect(isYamlWarning(present(problem))).toBe(true)
    expect(checkYaml(container(...lines, "      optional: true"), schema, names)).toEqual([])
    expect(checkYaml(container(...lines), schema)).toEqual([])
  })
})

describe("the fields of a kind", () => {
  test("a field's own description comes before the one of its type", () => {
    const path = ["spec", "containers", null, "env", null, "secretKeyRef"]
    expect(fieldAt(schema, path)?.schema.description).toBe("The key of a Secret.")
    expect(fieldAt(schema, ["metadata", "labels", "app"])?.schema.type).toBe("string")
    expect(fieldAt(schema, ["spec", "nothing"])).toBeUndefined()
  })

  test("the values a field takes", () => {
    const of = (name: string) => valuesOf(present(fieldAt(schema, ["spec", ...name.split(".")])))
    expect(of("hostNetwork")).toEqual(["true", "false"])
    expect(
      valuesOf(present(fieldAt(schema, ["spec", "containers", null, "imagePullPolicy"]))),
    ).toEqual(["Always", "IfNotPresent", "Never"])
  })
})

test("a missing Ingress backend blocks traffic, a required secret blocks startup", () => {
  const missing = { type: "missingObject", line: 1, from: 0, to: 3, name: "api" } as const
  const hint = (kind: "Service" | "Secret", nearest?: string) =>
    problemWords(translator(en), { ...missing, kind, nearest }).hint
  expect(hint("Service")).toContain("traffic")
  expect(hint("Secret")).toContain("can't start")
  expect(hint("Service", "apis")).toContain("apis")
})
