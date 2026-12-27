import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { describe } from "@/components/plan/describe"
import { needsDraftReview } from "@/model/draft-review"
import { echoT, plannedObject } from "@/test/fixtures"

const workload = { kind: "Deployment", name: "web" } as const
const replacing = { workload, paths: [] }
const scale: Schemas.Change = { op: "scale", workload, replicas: 3 }
const image: Schemas.Change = { op: "image", workload, image: "web:2" }
const variable: Schemas.Change = {
  op: "env",
  workload,
  changes: [{ op: "set", name: "A", value: "2" }],
}

function first<T>(items: T[]): T {
  const [one] = items
  if (!one) throw new Error("Expected a planned change")
  return one
}

function plan(rolling = false): Schemas.PlanResponse {
  const path = rolling ? "spec.template.spec.containers[name=web].image" : "spec.replicas"
  return {
    risk: { level: rolling ? "normal" : "low", reasons: [] },
    warnings: [],
    impact: [workload],
    objects: [
      plannedObject({
        changes: [{ path, after: "3" }],
        write: { type: "patch", uid: "web", operations: [] },
      }),
    ],
    preview: {
      databases: [],
      deletedDatabases: [],
      domains: [],
      removals: [],
      dataLoss: [],
      rollouts: [
        {
          workload,
          actions: rolling ? ["roll"] : ["scale"],
          fromReplicas: 2,
          replicas: 3,
          downtime: false,
        },
      ],
    },
  }
}

const summary = (p: Schemas.PlanResponse, ...changes: Schemas.Change[]) =>
  describe(echoT, { changes, service: workload }, p, () => ({ ready: 2, desired: 2 }))

test("scaling from two to three needs no confirmation", () => {
  const p = plan()
  expect(needsDraftReview(p, summary(p, scale), "quiet")).toBe(false)
})

test("an image or variable can roll without downtime", () => {
  const p = plan(true)
  expect(needsDraftReview(p, summary(p, image), replacing)).toBe(false)
  first(p.preview.rollouts).strategy = "RollingUpdate"
  first(p.objects).changes = [{ path: "spec.template.spec.containers[name=web].env", after: "A=2" }]
  expect(needsDraftReview(p, summary(p, variable), replacing)).toBe(false)
})

const named = { workload, paths: ["/tmp", "/cache"] }

test("apply when the bar names every scratch path for this workload", () => {
  const p = plan(true)
  p.preview.dataLoss = [{ kind: "emptyDir", workload, mountPaths: ["/cache", "/tmp"] }]
  expect(needsDraftReview(p, summary(p, image), named)).toBe(false)
  expect(needsDraftReview(p, summary(p, image), undefined)).toBe(true)
})

test("ask about unnamed scratch paths or a different workload", () => {
  const p = plan(true)
  const scratch = { kind: "emptyDir", workload } as const
  for (const loss of [
    { ...scratch, mountPaths: ["/tmp", "/logs"] },
    { ...scratch, workload: { ...workload, name: "api" }, mountPaths: ["/tmp"] },
    { ...scratch, workload: { ...workload, kind: "StatefulSet" as const }, mountPaths: ["/tmp"] },
    { ...scratch, mountPaths: [] },
  ]) {
    p.preview.dataLoss = [loss]
    expect(needsDraftReview(p, summary(p, image), named)).toBe(true)
  }
})

test("ask about claim data even at a named scratch path", () => {
  const p = plan(true)
  p.preview.dataLoss = [{ kind: "claimDeleted", claim: "files", workload, mountPaths: ["/tmp"] }]
  expect(needsDraftReview(p, summary(p, image), named)).toBe(true)
})

const checks: [string, (p: Schemas.PlanResponse) => void][] = [
  ["high risk", (p) => (p.risk.level = "high")],
  ["interruption", (p) => (first(p.preview.rollouts).downtime = true)],
  ["stop", (p) => (first(p.preview.rollouts).actions = ["stop"])],
  ["zero replicas", (p) => (first(p.preview.rollouts).replicas = 0)],
  ["a pending restart", (p) => (first(p.preview.rollouts).actions = ["pendingRestart"])],
  ["no planned objects", (p) => (p.objects = [])],
  ["loss of scratch data", (p) => p.preview.dataLoss.push({ kind: "emptyDir", workload })],
  [
    "a plan warning",
    (p) => p.warnings.push({ type: "httpsCertificate", hostname: "web.test", issuer: "local" }),
  ],
  ["a Kubernetes warning", (p) => (first(p.objects).warnings = ["deprecated"])],
  [
    "an owner",
    (p) =>
      first(p.objects).owners.push({ path: "spec.replicas", managers: ["other"], reappliers: [] }),
  ],
  [
    "a tool that restores a field",
    (p) =>
      first(p.objects).owners.push({
        path: "spec.replicas",
        managers: ["helm"],
        reappliers: ["Helm"],
      }),
  ],
  [
    "a conflict",
    (p) =>
      (first(p.objects).conflicts = [
        { manager: "helm", field: ".spec.replicas", controller: false },
      ]),
  ],
]
for (const [reason, change] of checks) {
  test(`ask about ${reason}`, () => {
    const p = plan()
    change(p)
    expect(needsDraftReview(p, summary(p, scale), "quiet")).toBe(true)
  })
}

test("ask about skipped services", () => {
  const p = plan()
  expect(needsDraftReview(p, summary(p, scale), "quiet", [{ name: "worker", tool: "Flux" }])).toBe(
    true,
  )
})

test("one sentence cannot cover a second change that describe could not read", () => {
  const p = plan()
  const said = summary(p, scale, {
    op: "probe",
    workload,
    probe: "readiness",
    set: { failureThreshold: 5 },
  })
  expect(said.lines.length).toBeGreaterThan(0)
  expect(needsDraftReview(p, said, "quiet")).toBe(true)
})

test("ask if a replacement was unexpected, unexplained or missing from the preview", () => {
  const p = plan(true)
  const said = summary(p, image)
  expect(needsDraftReview(p, said, "quiet")).toBe(true)
  expect(needsDraftReview(p, said, undefined)).toBe(true)
  expect(needsDraftReview(p, { ...said, said: [] }, replacing)).toBe(true)
  p.preview.rollouts = []
  expect(needsDraftReview(p, said, replacing)).toBe(true)
})

test("ask if the summary is empty or leaves removals to the review", () => {
  const p = plan()
  const said = summary(p, scale)
  expect(needsDraftReview(p, { ...said, lines: [] }, "quiet")).toBe(true)
  expect(needsDraftReview(p, { ...said, listsRemovals: true }, "quiet")).toBe(true)
})

test("ask if the rollout does not replace replicas one at a time", () => {
  const p = plan(true)
  for (const strategy of ["OnDelete", "Recreate", "unknown"]) {
    first(p.preview.rollouts).strategy = strategy
    expect(needsDraftReview(p, summary(p, image), replacing)).toBe(true)
  }
})
