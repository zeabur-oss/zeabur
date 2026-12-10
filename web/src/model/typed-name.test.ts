import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { en } from "@/i18n/en"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"
import { plannedObject } from "@/test/fixtures"
import { aroundName, awaitsName, recreated, typedName } from "@/model/typed-name"

type Change = Schemas.Change

const api = { kind: "Deployment", name: "api" } as const
const policies = { group: "networking.k8s.io", version: "v1", resource: "networkpolicies" }
const remove: Change = { op: "delete", resource: policies, name: "zeabur-isolate-api" }

describe("typed confirmation", () => {
  test("a deletion waits for the object's name; other plans do not", () => {
    expect(typedName([remove])).toBe("zeabur-isolate-api")
    expect(awaitsName([remove], "")).toBe(true)
    expect(awaitsName([remove], "zeabur-isolate")).toBe(true)
    expect(awaitsName([remove], "ZEABUR-ISOLATE-API")).toBe(true)
    expect(awaitsName([remove], " zeabur-isolate-api ")).toBe(false)
    expect(awaitsName([{ op: "restart", workload: api }], "")).toBe(false)
    expect(typedName([{ op: "restart", workload: api }])).toBe(undefined)
  })

  test("each language's prompt has one place for the name, whatever the name is", () => {
    for (const messages of [en, zhTW, zhCN]) {
      for (const name of ["web", "to", "e", "輸入"]) {
        const [before, after] = aroundName(messages["plan.typeName"])
        expect(`${before}${name}${after}`).toBe(messages["plan.typeName"](name))
      }
    }
  })

  test.each(["deleteProject", "forceDeleteProject"] as const)(
    "%s waits for the project's name",
    (op) => {
      const deletion = [{ op }]
      expect(awaitsName(deletion, "", "shop")).toBe(true)
      expect(awaitsName(deletion, "shop", "shop")).toBe(false)
    },
  )

  const target = { apiVersion: "apps/v1", kind: "StatefulSet", plural: "statefulsets", name: "db" }
  const replace = (dataLoss: Schemas.DataLoss[]) => ({
    objects: [
      plannedObject({ target, write: { type: "delete", foreground: true } }),
      plannedObject({ target, write: { type: "create", body: {} } }),
    ],
    preview: {
      dataLoss,
      databases: [],
      deletedDatabases: [],
      domains: [],
      removals: [],
      rollouts: [],
    },
  })
  const edit: Change[] = [
    {
      op: "edit",
      name: "db",
      yaml: "",
      resource: { group: "apps", version: "v1", resource: "statefulsets" },
    },
  ]

  test("a replace that loses claim data waits for the object's name; one that loses none does not", () => {
    const claims: Schemas.DataLoss = {
      kind: "claimsOfStatefulSet",
      workload: { kind: "StatefulSet", name: "db" },
      claim: "data",
    }
    const pods: Schemas.DataLoss = { ...claims, kind: "emptyDir", claim: null, volume: "tmp" }
    expect(recreated(replace([]))).toEqual([target])
    expect(typedName(edit, undefined, replace([claims]))).toBe("db")
    expect(awaitsName(edit, "", undefined, replace([claims]))).toBe(true)
    expect(awaitsName(edit, "db", undefined, replace([claims]))).toBe(false)
    expect(typedName(edit, undefined, replace([pods]))).toBe(undefined)
  })
})
