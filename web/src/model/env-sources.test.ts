import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"

import {
  changesOf,
  fromDotenv,
  keyEditsOf,
  problemsOf,
  removedFromEnv,
  toDotenv,
  type EnvRow,
  type KeyRef,
} from "@/model/env-edit"
import {
  expands,
  keyChanges,
  moveRow,
  moveTarget,
  startRows,
  takenKeysOf,
  variableConfigMaps,
} from "@/model/env-sources"
import { overriddenBy } from "@/model/imported-keys"

const workload = { kind: "Deployment", name: "web" } as const
const token: KeyRef = { kind: "Secret", name: "web-env", key: "TOKEN" }
const env = (name: string, value: string): EnvRow => ({
  id: name,
  container: "app",
  name,
  value,
  was: { name, value },
  removed: false,
})
/** A row that reads `from`, read-only in the editor. */
const ref = (name: string, from: KeyRef): EnvRow => ({
  id: name,
  container: "app",
  name,
  value: "",
  was: { name, from },
  removed: false,
  from,
})

describe("moving a variable into a Secret", () => {
  const moved = { ...env("TOKEN", "t"), from: token, moved: true }

  test("sets the env entry to read the key, in its place", () => {
    expect(changesOf([moved])).toEqual([
      {
        container: "app",
        changes: [{ name: "TOKEN", op: "set", valueFrom: { secretName: "web-env", key: "TOKEN" } }],
      },
    ])
  })

  test("writes the value into the key", () => {
    expect(keyEditsOf([moved])).toEqual([
      { kind: "Secret", name: "web-env", changes: [{ key: "TOKEN", op: "set", value: "t" }] },
    ])
  })

  test("creates the Secret when it is missing, else changes its data", () => {
    const edits = keyEditsOf([moved])
    expect(keyChanges(edits, () => false)).toEqual([
      {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name: "web-env" },
          type: "Opaque",
          stringData: { TOKEN: "t" },
        },
      },
    ])
    expect(keyChanges(edits, () => true)).toEqual([
      {
        op: "data",
        kind: "Secret",
        name: "web-env",
        changes: [{ key: "TOKEN", op: "set", value: "t" }],
      },
    ])
  })
})

test("moving a variable back sets its value in env and leaves the key", () => {
  const back = { ...ref("TOKEN", token), value: "t", from: undefined }
  expect(changesOf([back])).toEqual([
    { container: "app", changes: [{ name: "TOKEN", op: "set", value: "t" }] },
  ])
  expect(keyEditsOf([back])).toEqual([])
})

describe("a row that reads a key", () => {
  test("keeps its name, so the reference it reads is never rebuilt", () => {
    expect(changesOf([{ ...ref("TOKEN", token), name: "RENAMED" }])).toEqual([])
  })

  const reads = ref("TOKEN", token)

  test("changes nothing as it stands, and never writes the key", () => {
    expect(changesOf([reads])).toEqual([])
    expect(keyEditsOf([{ ...reads, value: "typed" }])).toEqual([])
  })

  test("is removed from env, and the key stays", () => {
    const removed = { ...reads, removed: true }
    expect(changesOf([removed])).toEqual([
      { container: "app", changes: [{ name: "TOKEN", op: "remove" }] },
    ])
    expect(keyEditsOf([removed])).toEqual([])
    expect(removedFromEnv([removed], "app")).toEqual(["TOKEN"])
  })
})

test("the .env text holds only the rows with a value, and keeps the others", () => {
  const rows = [env("PORT", "80"), ref("TOKEN", token)]
  expect(toDotenv(rows)).toBe("PORT=80")
  const next = fromDotenv(rows, "app", [{ name: "PORT", value: "81", line: 1 }])
  expect(next.map((row) => [row.name, row.value, row.removed]).sort()).toEqual([
    ["PORT", "81", false],
    ["TOKEN", "", false],
  ])
})

test("an env entry that overrides a key another source gives is valid until it changes", () => {
  const taken = new Map([["app", new Set(["TOKEN"])]])
  expect(problemsOf([env("TOKEN", "t")], taken).size).toBe(0)
  expect(Object.fromEntries(problemsOf([{ ...env("TOKEN", "t"), value: "u" }], taken))).toEqual({
    TOKEN: "taken",
  })
})

describe("the editor's first rows", () => {
  const entries = [
    {
      container: "app",
      env: {
        name: "PORT",
        value: "80",
        source: { kind: "Literal" },
        origin: { kind: "Deployment", name: "web" },
      } satisfies Schemas.EnvVar,
    },
    {
      container: "app",
      env: {
        name: "TOKEN",
        source: { kind: "Secret", name: "web-env", key: "TOKEN" },
        origin: { kind: "Deployment", name: "web" },
      } satisfies Schemas.EnvVar,
    },
  ]
  const start = (staged: Schemas.Change[]) =>
    startRows({
      entries,
      staged,
      workload,
      fallback: "app",
      newRow: (container) => ({ id: "new", container, name: "", value: "", removed: false }),
    })

  test("hold the values and the keys in env order", () => {
    expect(start([]).map((r) => [r.name, r.value, r.from?.key])).toEqual([
      ["PORT", "80", undefined],
      ["TOKEN", "", "TOKEN"],
    ])
  })

  test("take the staged env edits and leave staged key values to their object", () => {
    const rows = start([
      {
        op: "env",
        workload,
        container: "app",
        changes: [{ name: "PORT", op: "set", valueFrom: { secretName: "web-env", key: "PORT" } }],
      },
      {
        op: "data",
        kind: "Secret",
        name: "web-env",
        changes: [{ key: "TOKEN", op: "set", value: "staged" }],
      },
    ])
    expect(rows.map((r) => [r.name, r.value, r.from?.key])).toEqual([
      ["PORT", "", "PORT"],
      ["TOKEN", "", "TOKEN"],
    ])
    expect(keyEditsOf(rows)).toEqual([])
  })
})

test("a reference staged elsewhere stays a reference and writes nothing", () => {
  const rows = startRows({
    entries: [],
    staged: [
      {
        op: "env",
        workload,
        container: "app",
        changes: [{ name: "URL", op: "set", valueFrom: { configMapName: "shared", key: "URL" } }],
      },
    ],
    workload,
    fallback: "app",
    newRow: (container) => ({ id: "new", container, name: "", value: "", removed: false }),
  })
  expect(keyEditsOf(rows)).toEqual([])
  expect(changesOf(rows)).toEqual([
    {
      container: "app",
      changes: [{ name: "URL", op: "set", valueFrom: { configMapName: "shared", key: "URL" } }],
    },
  ])
})

describe("which source a variable comes from", () => {
  const imports = [
    { source: "first", names: ["A", "B"] },
    { source: "second", names: ["B"] },
  ]

  test("an env entry wins over every import", () => {
    expect(overriddenBy("A", 0, new Set(["A"]), imports)).toEqual({ env: true })
  })

  test("a later import wins over an earlier one", () => {
    expect(overriddenBy("B", 0, new Set(), imports)).toEqual({ source: "second" })
    expect(overriddenBy("B", 1, new Set(), imports)).toBeUndefined()
    expect(overriddenBy("A", 0, new Set(), imports)).toBeUndefined()
  })
})

describe("a value Kubernetes reads differently in env and in a Secret", () => {
  test("a value that expands another variable or escapes a dollar can't move", () => {
    expect(expands("https://$(HOST)/api")).toBe(true)
    expect(expands("price: $$5")).toBe(true)
  })

  test("a value with a plain dollar sign means the same in both places", () => {
    expect(expands("pa$word")).toBe(false)
    expect(expands("$HOME and ${HOME}")).toBe(false)
  })
})

describe("the key a variable moves into", () => {
  const into = (target: Partial<Parameters<typeof moveTarget>[0]>) =>
    moveTarget({
      name: "web-env",
      key: "TOKEN",
      secrets: ["web-env"],
      isNew: false,
      held: [],
      ...target,
    })

  test("is a key of an existing Secret, or of a new one with a valid name", () => {
    expect(into({}).ref).toEqual(token)
    expect(into({ name: " app-env ", isNew: true, held: undefined }).ref).toEqual({
      ...token,
      name: "app-env",
    })
  })

  test("waits until the existing Secret's keys are read", () => {
    expect(into({ held: undefined })).toMatchObject({ ref: undefined, unread: true })
  })

  test("is not a key the Secret holds, another variable reads or another edit writes", () => {
    expect(into({ held: ["TOKEN"] })).toMatchObject({ ref: undefined, keyTaken: true })
    expect(into({ taken: [token] })).toMatchObject({ ref: undefined, keyTaken: true })
    expect(into({ key: "OTHER", taken: [token] }).ref).toEqual({ ...token, key: "OTHER" })
  })

  test("needs a valid key, and a valid name no Secret has for a new Secret", () => {
    expect(into({ name: "Web_Env", isNew: true })).toMatchObject({ ref: undefined, badName: true })
    expect(into({ isNew: true })).toMatchObject({ ref: undefined, nameTaken: true })
    expect(into({ key: "A B" })).toMatchObject({ ref: undefined, badKey: true })
  })
})

describe("a move", () => {
  test("marks the row to write its value into the key", () => {
    expect(moveRow([env("TOKEN", "t")], "TOKEN", token, () => undefined)).toEqual([
      { ...env("TOKEN", "t"), from: token, moved: true },
    ])
  })

  test("back takes the key's value, or the value that was moving", () => {
    const back = (row: EnvRow) => moveRow([row], "TOKEN", undefined, () => "stored")[0]?.value
    expect(back(ref("TOKEN", token))).toBe("stored")
    expect(back({ ...env("TOKEN", "t"), from: token, moved: true })).toBe("t")
  })
})

test("the keys a move must not write are those read or staged", () => {
  const keys = takenKeysOf({
    rows: [ref("A", token), { ...ref("B", { ...token, key: "B" }), removed: true }],
    draft: {
      changes: [
        {
          op: "data",
          kind: "ConfigMap",
          name: "cfg",
          changes: [{ key: "Y", op: "set", value: "" }],
        },
      ],
    },
  })
  expect(keys).toEqual([token, { kind: "ConfigMap", name: "cfg", key: "Y" }])
})

test("variable sources keep other ConfigMap names without exposing their values", () => {
  const items = ["used", "chosen", "other"].map((name) => ({
    origin: { name },
    data: { key: name },
  }))
  const { names, values } = variableConfigMaps(items, [
    { kind: "ConfigMap", name: "used" },
    { kind: "ConfigMap", name: "chosen" },
    { kind: "Secret", name: "other" },
    undefined,
  ])
  expect([...names]).toEqual(["used", "chosen", "other"])
  expect([...values]).toEqual([
    ["used", { key: "used" }],
    ["chosen", { key: "chosen" }],
  ])
})
