import { expect, test } from "bun:test"

import type { EnvRow, KeyRef } from "@/model/env-edit"
import { filterGroup, groupVariables } from "@/model/env-groups"
import type { Service } from "@/model/service"

const token: KeyRef = { kind: "Secret", name: "web-env", key: "TOKEN" }
const row = (name: string, more: Partial<EnvRow> = {}): EnvRow => ({
  id: name,
  container: "web",
  name,
  value: "",
  was: { name, value: "" },
  removed: false,
  ...more,
})
const origin = (fieldPath: string) => ({
  apiVersion: "apps/v1",
  kind: "Deployment",
  name: "web",
  namespace: "shop",
  fieldPath,
})
const containers: Service["containers"] = [
  {
    name: "web",
    origin: origin("containers[0]"),
    mounts: [],
    env: [
      { name: "TOKEN", source: token, origin: origin("env[0]") },
      {
        name: "DB_PASSWORD",
        source: { kind: "Secret", name: "db", key: "password" },
        origin: origin("env[1]"),
      },
      {
        name: "POD_NAME",
        source: { kind: "PodField", key: "metadata.name" },
        origin: origin("env[2]"),
      },
    ],
    importedEnv: [
      {
        source: { kind: "ConfigMap", name: "shared" },
        readOnly: false,
        origin: origin("envFrom[0]"),
      },
    ],
  },
]

test("variables are grouped by the object they are read from, config files first", () => {
  const rows = [
    row("PORT"),
    row("TOKEN", { from: token, was: { name: "TOKEN", value: "", from: token } }),
  ]
  const { own, objects, system } = groupVariables({ containers }, rows)
  expect(own.map((r) => r.name)).toEqual(["PORT"])
  expect(objects.map((o) => `${o.kind}/${o.name}`)).toEqual([
    "ConfigMap/shared",
    "Secret/db",
    "Secret/web-env",
  ])
  expect(objects[1]?.given.map((g) => g.env.name)).toEqual(["DB_PASSWORD"])
  expect(objects[2]?.rows.map((r) => r.name)).toEqual(["TOKEN"])
  expect(system.map((g) => g.env.name)).toEqual(["POD_NAME"])
})

test("a row moved to a secret stays with the service's variables until it is saved", () => {
  const moved = row("PORT", { from: token, moved: true })
  expect(groupVariables({ containers: [] }, [moved]).own).toEqual([moved])
})

test("a filter leaves the object variables whose name, value or object it matches", () => {
  const rows = [row("TOKEN", { from: token, was: { name: "TOKEN", value: "", from: token } })]
  const { objects } = groupVariables({ containers }, rows)
  const left = (needle: string, openId?: string) =>
    objects.flatMap((group) => {
      const { items, imports } = filterGroup(group, {
        matches: (...words) => words.some((word) => word?.toLowerCase().includes(needle)),
        keysOf: () => [{ name: "LOG_LEVEL", value: "debug" }],
        valueOf: ({ key }) => (key === "password" ? "hunter2" : undefined),
        openId,
      })
      return [
        ...items.map((item) => ("env" in item ? item.env.name : item.name)),
        ...imports.map(({ imported }) => imported.source.name),
      ]
    })
  expect(left("token")).toEqual(["TOKEN"])
  expect(left("hunter")).toEqual(["DB_PASSWORD"])
  expect(left("debug")).toEqual(["shared"])
  expect(left("web-env")).toEqual(["TOKEN"])
  expect(left("nothing")).toEqual([])
  expect(left("nothing", "TOKEN")).toEqual(["TOKEN"])
})
