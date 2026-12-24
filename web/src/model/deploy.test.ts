import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { AppTemplate } from "@/model/app-templates"
import { madeBy, needsDecision } from "@/model/deploy"

type Plan = Parameters<typeof needsDecision>[0]

const plan = (patch: Partial<Plan> = {}): Plan => ({
  risk: { level: "low", reasons: [] },
  warnings: [],
  objects: [],
  ...patch,
})
const warning = (patch: Record<string, unknown>) => patch as Schemas.PlanWarning
const object = (patch: Partial<Schemas.PlannedObject>) => patch as Schemas.PlannedObject

describe("a deploy without a review", () => {
  test("goes on when nothing is to decide", () => {
    expect(needsDecision(plan())).toBe(false)
    expect(needsDecision(plan({ risk: { level: "normal", reasons: [] } }))).toBe(false)
    const informs = [
      warning({ type: "httpsCertificate" }),
      warning({ type: "someNodes", selected: true }),
    ]
    expect(needsDecision(plan({ warnings: informs, objects: [object({})] }))).toBe(false)
  })

  test("stops for a high risk, a warning, a conflict, or a warning of Kubernetes", () => {
    expect(needsDecision(plan({ risk: { level: "high", reasons: [] } }))).toBe(true)
    expect(needsDecision(plan({ warnings: [warning({ type: "someNodes" })] }))).toBe(true)
    expect(needsDecision(plan({ warnings: [warning({ type: "newlyAdded" })] }))).toBe(true)
    const conflicts = [{ manager: "helm", controller: false, field: ".spec.replicas" }]
    expect(needsDecision(plan({ objects: [object({ conflicts })] }))).toBe(true)
    expect(needsDecision(plan({ objects: [object({ warnings: ["deprecated"] })] }))).toBe(true)
  })
})

test("a template's service comes before the databases it uses and the services beside it", () => {
  const services: AppTemplate["services"] = [
    { name: "ghost-mysql", engine: "mysql" },
    { name: "ghost" },
    { name: "ghost-worker" },
  ]
  const app = { main: { kind: "Deployment", name: "ghost" }, services } as AppTemplate
  expect(madeBy(app)).toEqual({
    first: "ghost",
    stores: [{ name: "ghost-mysql", engine: "mysql" }],
    others: ["ghost-worker"],
  })
  expect(madeBy({ services: [{ name: "db", engine: "postgresql" }] } as AppTemplate)).toEqual({
    first: "db",
    stores: [],
    others: [],
  })
})
