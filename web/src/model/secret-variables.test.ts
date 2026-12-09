import { describe, expect, test } from "bun:test"

import { parseDotenv } from "@/model/env-edit"
import { secretVariableChanges, secretVariablesProblem } from "@/model/secret-variables"

const base = {
  workload: { kind: "Deployment" as const, name: "bot" },
  container: "bot",
  values: { API_KEY: "s3cret" },
}

describe("secretVariableChanges", () => {
  test("a service without its Secret gets one, read by the container", () => {
    expect(secretVariableChanges({ ...base, exists: false, imported: false })).toEqual([
      {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name: "bot-env", labels: { "app.kubernetes.io/name": "bot" } },
          type: "Opaque",
          stringData: { API_KEY: "s3cret" },
        },
      },
      {
        op: "envImport",
        workload: base.workload,
        container: "bot",
        kind: "Secret",
        name: "bot-env",
      },
    ])
  })

  test("a Secret the container reads gets the keys and nothing else", () => {
    expect(secretVariableChanges({ ...base, exists: true, imported: true })).toEqual([
      {
        op: "data",
        kind: "Secret",
        name: "bot-env",
        changes: [{ op: "set", key: "API_KEY", value: "s3cret" }],
      },
    ])
  })

  test("a Secret the container does not read yet is imported", () => {
    const changes = secretVariableChanges({ ...base, exists: true, imported: false })
    expect(changes.map((c) => c.op)).toEqual(["data", "envImport"])
  })
})

describe("secretVariablesProblem", () => {
  const problem = (text: string, taken: string[] = []) =>
    secretVariablesProblem(parseDotenv(text), new Set(taken))

  test("lines that read as variables pass", () => {
    expect(problem("API_KEY=a\nexport TOKEN='b c'")).toBeUndefined()
  })

  test("nothing to add, a line that is not NAME=value, and a bad name are refused", () => {
    expect(problem("")).toEqual({ kind: "empty" })
    expect(problem("API_KEY=a\nnot a line")).toEqual({ kind: "unread", line: 2 })
    expect(problem("1ST=a")).toEqual({ kind: "invalid", name: "1ST" })
  })

  test("a name the container sets in env is refused, as env would win over the secret", () => {
    expect(problem("NOTE=a", ["NOTE"])).toEqual({ kind: "taken", name: "NOTE" })
  })

  test("a container that reads the Secret with a prefix is refused, as it would see other names", () => {
    expect(secretVariablesProblem(parseDotenv("API_KEY=a"), new Set(), "APP_")).toEqual({
      kind: "prefixed",
      prefix: "APP_",
    })
  })
})
