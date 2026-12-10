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
  changeRow,
  keyChanges,
  keysOf,
  moveTarget,
  startRows,
  withHidden,
  withRevealed,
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
/** A row that reads `from`, its value unknown unless given. */
const ref = (name: string, from: KeyRef, value?: string): EnvRow => ({
  id: name,
  container: "app",
  name,
  value: value ?? "",
  was: value === undefined ? { name, from } : { name, value, from },
  removed: false,
  from,
  hidden: value === undefined,
})

describe("moving a variable into a Secret", () => {
  const moved = { ...env("TOKEN", "t"), from: token }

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
  const back = { ...ref("TOKEN", token, "t"), from: undefined }
  expect(changesOf([back])).toEqual([
    { container: "app", changes: [{ name: "TOKEN", op: "set", value: "t" }] },
  ])
  expect(keyEditsOf([back])).toEqual([])
})

describe("a row that reads a Secret key without the right to read it", () => {
  const hidden = ref("TOKEN", token)

  test("changes nothing as it stands", () => {
    expect(changesOf([hidden])).toEqual([])
    expect(keyEditsOf([hidden])).toEqual([])
  })

  test("takes a new value into the key, not into env", () => {
    const typed = { ...hidden, value: "new", hidden: false }
    expect(changesOf([typed])).toEqual([])
    expect(keyEditsOf([typed])).toEqual([
      { kind: "Secret", name: "web-env", changes: [{ key: "TOKEN", op: "set", value: "new" }] },
    ])
  })

  test("takes an empty value typed over the dots", () => {
    expect(keyEditsOf([{ ...hidden, value: "", hidden: false }])).toEqual([
      { kind: "Secret", name: "web-env", changes: [{ key: "TOKEN", op: "set", value: "" }] },
    ])
  })

  test("is removed from env, and the key stays", () => {
    const removed = { ...hidden, removed: true }
    expect(changesOf([removed])).toEqual([
      { container: "app", changes: [{ name: "TOKEN", op: "remove" }] },
    ])
    expect(keyEditsOf([removed])).toEqual([])
    expect(removedFromEnv([removed], "app")).toEqual(["TOKEN"])
  })

  test("shows dots again once the Secret is hidden, unless a new value was typed", () => {
    const [shown] = withRevealed([hidden], "web-env", { TOKEN: { value: "t" } })
    const typed = { ...ref("B", { ...token, key: "B" }), value: "new", hidden: false }
    expect(withHidden([shown as EnvRow, typed], "web-env").map((r) => [r.value, r.hidden])).toEqual(
      [
        ["", true],
        ["new", false],
      ],
    )
    expect(withHidden([shown as EnvRow], "other")).toEqual([shown as EnvRow])
  })

  test("shows the stored value once the Secret is revealed", () => {
    const [shown] = withRevealed([hidden], "web-env", { TOKEN: { value: "t" } })
    expect(shown).toMatchObject({ value: "t", hidden: false, was: { value: "t" } })
    expect(keyEditsOf([shown as EnvRow])).toEqual([])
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

test("the editor stands in only for the keys it writes", () => {
  const rows = [
    env("PORT", "80"),
    ref("TOKEN", token),
    { ...ref("B", { ...token, key: "B" }), value: "b", hidden: false },
  ]
  expect(keysOf(keyEditsOf(rows))).toEqual(["Secret/web-env/B"])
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
  const start = (staged: Schemas.Change[], known?: string) =>
    startRows({
      entries,
      valueOf: () => known,
      staged,
      workload,
      fallback: "app",
      newRow: (container) => ({ id: "new", container, name: "", value: "", removed: false }),
    })

  test("hold the values and the keys in env order, a Secret's value hidden until known", () => {
    expect(start([]).map((r) => [r.name, r.value, r.from?.key, r.hidden])).toEqual([
      ["PORT", "80", undefined, false],
      ["TOKEN", "", "TOKEN", true],
    ])
  })

  test("take the staged moves and key values", () => {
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
    expect(rows.map((r) => [r.name, r.value, r.from?.key, r.hidden])).toEqual([
      ["PORT", "", "PORT", true],
      ["TOKEN", "staged", "TOKEN", false],
    ])
  })
})

test("a reference staged elsewhere starts with the key's value and writes nothing", () => {
  const shared = { kind: "ConfigMap", name: "shared", key: "URL" } as const
  const staged: Schemas.Change[] = [
    {
      op: "env",
      workload,
      container: "app",
      changes: [{ name: "URL", op: "set", valueFrom: { configMapName: "shared", key: "URL" } }],
    },
  ]
  const rows = (known?: string) =>
    startRows({
      entries: [],
      valueOf: () => known,
      staged,
      workload,
      fallback: "app",
      newRow: (container) => ({ id: "new", container, name: "", value: "", removed: false }),
    })
  expect(rows("https://x").map((r) => [r.value, r.hidden, r.from])).toEqual([
    ["https://x", false, shared],
  ])
  expect(keyEditsOf(rows("https://x"))).toEqual([])
  expect(rows(undefined).map((r) => r.hidden)).toEqual([true])
  expect(keyEditsOf(rows(undefined))).toEqual([])
  expect(changesOf(rows("https://x"))).toEqual([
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

describe("the key a variable moves into", () => {
  test("is a key of an existing Secret, or of a new one with a valid name", () => {
    expect(moveTarget("web-env", "TOKEN", false).ref).toEqual(token)
    expect(moveTarget(" web-env ", "TOKEN", true).ref).toEqual(token)
  })

  test("needs a valid name for a new Secret and a valid key", () => {
    expect(moveTarget("Web_Env", "TOKEN", true)).toMatchObject({ ref: undefined, badName: true })
    expect(moveTarget("web-env", "A B", false)).toMatchObject({ ref: undefined, badKey: true })
  })
})

test("rows that read the same key share one value", () => {
  const a = ref("A", token)
  const b = ref("B", token)
  const rows = changeRow([a, b, env("C", "c")], { ...a, value: "first", hidden: false })
  expect(rows.map((r) => [r.name, r.value, r.hidden])).toEqual([
    ["A", "first", false],
    ["B", "first", false],
    ["C", "c", undefined],
  ])
  expect(keyEditsOf(rows)).toEqual([
    { kind: "Secret", name: "web-env", changes: [{ key: "TOKEN", op: "set", value: "first" }] },
  ])
  const moved = changeRow([a, env("C", "c")], { ...env("C", "c"), from: token })
  expect(moved.map((r) => r.value)).toEqual(["c", "c"])
})
