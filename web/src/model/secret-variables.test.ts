import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"

import {
  changesOf,
  fromDotenv,
  problemsOf,
  removedFromEnv,
  secretEditsOf,
  toDotenv,
  type EnvRow,
} from "@/model/env-edit"
import { ownSecretChanges, secretRows, startRows, withRevealed } from "@/model/secret-variables"

const workload = { kind: "Deployment", name: "web" } as const
const env = (name: string, value: string): EnvRow => ({
  id: name,
  container: "app",
  name,
  value,
  was: { name, value },
  removed: false,
})

describe("moving a variable with the lock", () => {
  test("into the Secret removes it from env and sets the key", () => {
    const rows = [{ ...env("TOKEN", "t"), secret: true }]
    expect(changesOf(rows)).toEqual([
      { container: "app", changes: [{ name: "TOKEN", op: "remove" }] },
    ])
    expect(secretEditsOf(rows)).toEqual([{ key: "TOKEN", op: "set", value: "t" }])
  })

  test("out of the Secret removes the key and sets it in env", () => {
    const [row] = secretRows("app", ["TOKEN"], { TOKEN: { value: "t" } }) as [EnvRow]
    const rows = [{ ...row, secret: false }]
    expect(changesOf(rows)).toEqual([
      { container: "app", changes: [{ name: "TOKEN", op: "set", value: "t" }] },
    ])
    expect(secretEditsOf(rows)).toEqual([{ key: "TOKEN", op: "remove" }])
  })
})

describe("a secret row without the right to read it", () => {
  const [hidden] = secretRows("app", ["TOKEN"]) as [EnvRow]

  test("is masked and changes nothing as it stands", () => {
    expect(hidden).toMatchObject({ hidden: true, value: "" })
    expect(secretEditsOf([hidden])).toEqual([])
    expect(changesOf([hidden])).toEqual([])
  })

  test("takes a new value without the old one", () => {
    expect(secretEditsOf([{ ...hidden, value: "new", hidden: false }])).toEqual([
      { key: "TOKEN", op: "set", value: "new" },
    ])
  })

  test("takes an empty value typed over the dots", () => {
    expect(secretEditsOf([{ ...hidden, hidden: false, value: "" }])).toEqual([
      { key: "TOKEN", op: "set", value: "" },
    ])
  })

  test("is removed by its key", () => {
    expect(secretEditsOf([{ ...hidden, removed: true }])).toEqual([{ key: "TOKEN", op: "remove" }])
  })

  test("shows the stored value once revealed", () => {
    expect(withRevealed([hidden], { TOKEN: { value: "t" } }, "app")[0]).toMatchObject({
      value: "t",
      hidden: false,
    })
  })
})

test("the .env text holds only env rows and keeps secret rows", () => {
  const [secret] = secretRows("app", ["TOKEN"]) as [EnvRow]
  const rows = [env("A", "1"), secret]
  expect(toDotenv(rows)).toBe("A=1")
  expect(fromDotenv(rows, "app", [{ name: "B", value: "2", line: 1 }])).toEqual([
    secret,
    { ...env("A", "1"), removed: true },
    { id: "text-1", container: "app", name: "B", value: "2", removed: false },
  ])
})

describe("the plan's changes for the Secret", () => {
  const set = [{ key: "TOKEN", op: "set", value: "t" }]

  test("create it when missing, and read it", () => {
    expect(
      ownSecretChanges({ workload, container: "app", exists: false, imported: false }, set),
    ).toEqual([
      {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name: "web-env", labels: { "app.kubernetes.io/name": "web" } },
          type: "Opaque",
          stringData: { TOKEN: "t" },
        },
      },
      { op: "envImport", workload, container: "app", kind: "Secret", name: "web-env" },
    ])
  })

  test("set its keys when the container reads it already", () => {
    expect(
      ownSecretChanges({ workload, container: "app", exists: true, imported: true }, set),
    ).toEqual([{ op: "data", kind: "Secret", name: "web-env", changes: set }])
  })

  test("nothing when no secret row changes", () => {
    expect(
      ownSecretChanges({ workload, container: "app", exists: false, imported: false }, []),
    ).toEqual([])
  })
})

describe("the editor's first rows", () => {
  const own = { name: "web-env", container: "app" }
  let next = 0
  const newRow = (container: string): EnvRow => ({
    id: `new-${next++}`,
    container,
    name: "",
    value: "",
    removed: false,
  })
  const literal = [
    {
      container: "app",
      env: {
        name: "A",
        value: "1",
        source: { kind: "Literal" },
        origin: { kind: "Deployment", name: "web" },
      } satisfies Schemas.EnvVar,
    },
  ]

  test("hold the env and the Secret's keys, with the staged changes to the Secret applied", () => {
    const rows = startRows({
      literal,
      secret: secretRows("app", ["TOKEN"]),
      staged: [
        {
          op: "data",
          kind: "Secret",
          name: "web-env",
          changes: [
            { key: "TOKEN", op: "set", value: "new" },
            { key: "OTHER", op: "set", value: "o" },
          ],
        },
        { op: "env", workload, container: "app", changes: [{ name: "A", op: "remove" }] },
      ],
      workload,
      own,
      fallback: "app",
      newRow,
    })
    expect(rows.map((r) => [r.name, r.value, Boolean(r.secret), r.removed])).toEqual([
      ["A", "1", false, true],
      ["TOKEN", "new", true, false],
      ["OTHER", "o", true, false],
    ])
    expect(secretEditsOf(rows)).toEqual([
      { key: "TOKEN", op: "set", value: "new" },
      { key: "OTHER", op: "set", value: "o" },
    ])
  })
})

test("an env entry that overrides a key of the Secret is valid until one of them changes", () => {
  const [secret] = secretRows("app", ["TOKEN"]) as [EnvRow]
  const taken = new Map([["app", new Set(["TOKEN"])]])
  expect(problemsOf([env("TOKEN", "t"), secret], taken).size).toBe(0)
  const renamed = { ...env("TOKEN", "t"), value: "u" }
  expect(Object.fromEntries(problemsOf([renamed, secret], taken))).toEqual({ TOKEN: "duplicate" })
})

test("revealing the Secret while editing adds the keys no row holds yet", () => {
  const rows = withRevealed([env("PORT", "80")], { TOKEN: { value: "t" } }, "app")
  expect(rows.map((row) => [row.name, row.value, row.secret ?? false])).toEqual([
    ["PORT", "80", false],
    ["TOKEN", "t", true],
  ])
})

test("removing a key of the Secret removes nothing from env of the same name", () => {
  const [secret] = secretRows("app", ["DATABASE_URL"]) as [EnvRow]
  const rows = [env("DATABASE_URL", "x"), { ...secret, removed: true }]
  expect(removedFromEnv(rows, "app")).toEqual([])
  expect(removedFromEnv([{ ...env("DATABASE_URL", "x"), removed: true }], "app")).toEqual([
    "DATABASE_URL",
  ])
})
