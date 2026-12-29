import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { ComponentEntry } from "@/model/component-list"
import {
  conflictsOf,
  isChanged,
  needsDecision,
  nextOf,
  takeOverOf,
  touchesOthers,
} from "@/model/component-plan"
import { componentPlan } from "@/test/fixtures"

const write = (patch: Partial<Schemas.ObjectWrite> = {}): Schemas.ObjectWrite => ({
  kind: "HelmChart",
  name: "keel",
  namespace: "kube-system",
  op: "apply",
  takeOver: false,
  ...patch,
})

const conflict: Schemas.FieldConflict = {
  field: ".spec.valuesContent",
  manager: "kubectl",
  controller: false,
}

const step = (
  state: Schemas.StepState,
  writes: Schemas.ObjectWrite[] = [],
  component = "keel",
): Schemas.ComponentStep => ({ id: component, component, release: component, state, writes })

const installed = (patch: Partial<Schemas.Installation> = {}) =>
  ({
    installation: { component: "keel", source: "zeabur", running: true, ...patch },
    word: "running",
    health: "ok",
  }) as ComponentEntry["installed"]

const idle = { changed: false }

describe("the next step of a component", () => {
  test("follows its state", () => {
    const pending = componentPlan({ next: "keel", steps: [step("pending")] })
    const done = componentPlan({ steps: [step("ready")], done: true })
    const behind = installed({ version: "1", tested: "2", upgrade: "behind-minor" })
    expect(nextOf(pending, undefined, idle)).toBe("install")
    expect(nextOf(pending, behind, idle)).toBe("update")
    expect(nextOf(pending, installed({ outdated: true }), idle)).toBe("applyChanges")
    expect(nextOf(pending, installed({ unstarted: ["crds"] }), idle)).toBe("continue")
    expect(nextOf(done, installed(), idle)).toBeUndefined()
    expect(nextOf(done, installed(), { changed: true })).toBe("save")
  })

  test("is the install when only a component it needs is ready", () => {
    const plan = (own: Schemas.StepState) =>
      componentPlan({
        next: "keel",
        steps: [step("ready", [], "cert-manager"), step(own), step("pending")],
      })
    expect(nextOf(plan("pending"), undefined, idle)).toBe("install")
    expect(nextOf(plan("ready"), undefined, idle)).toBe("continue")
  })

  test("is the update when a part of the component needs none", () => {
    const plan = componentPlan({ next: "keel", steps: [step("ready"), step("pending")] })
    expect(
      nextOf(plan, installed({ version: "1", tested: "2", upgrade: "behind-minor" }), idle),
    ).toBe("update")
  })

  test("never offers to repeat a step when the plan has no next write", () => {
    const failed = componentPlan({ steps: [step("failed")] })
    expect(nextOf(failed, undefined, idle)).toBeUndefined()
    const unhealthy = componentPlan({
      steps: [step("ready")],
      checks: [
        { component: "keel", name: "ready", state: "failed", advice: "", timeoutSeconds: 1 },
      ],
    })
    expect(nextOf(unhealthy, installed(), idle)).toBeUndefined()
  })

  test("is the decision about another tool's values, before anything else", () => {
    const plan = componentPlan({ steps: [step("failed", [write({ conflicts: [conflict] })])] })
    expect(nextOf(plan, installed(), idle)).toBe("takeOver")
  })
})

describe("a decision", () => {
  const plan = componentPlan({ steps: [step("pending", [write({ conflicts: [conflict] })])] })

  test("is a conflict until the person takes its fields over", () => {
    expect(needsDecision(plan, plan)).toBe(true)
    expect(takeOverOf(conflictsOf(plan))).toEqual([
      {
        kind: "HelmChart",
        name: "keel",
        namespace: "kube-system",
        fields: [".spec.valuesContent"],
      },
    ])
    const taken = write({ conflicts: [conflict], takeOver: true })
    expect(needsDecision(componentPlan({ steps: [step("pending", [taken])] }), plan)).toBe(false)
  })

  test("is a warning the person has not seen", () => {
    const warned = componentPlan({
      warnings: [
        {
          type: "restarts",
          component: "dragonfly-operator",
          databases: [{ namespace: "shop", name: "redis", members: 1 }],
        },
      ],
    })
    expect(needsDecision(warned, componentPlan())).toBe(true)
    expect(needsDecision(warned, warned)).toBe(false)
  })
})

test("a value is a change only when the cluster holds another one", () => {
  const release: Schemas.ComponentRelease = {
    component: "keel",
    release: "keel",
    settingsVersion: null,
    inline: false,
    patches: {},
    catalog: {},
    layer: { poll: true },
    generated: [],
    write: false,
    problems: [],
  }
  const fields = { forms: {}, releases: [release], secrets: [] }
  const values = (layer: Record<string, unknown>) => ({ keel: { releases: { keel: layer } } })
  expect(isChanged(fields, {})).toBe(false)
  expect(isChanged(fields, values({ poll: true }))).toBe(false)
  expect(isChanged(fields, values({ poll: false }))).toBe(true)
})

test("an install that writes a running component is not free of effects", () => {
  const plan = componentPlan({ steps: [step("pending", [], "traefik"), step("pending")] })
  expect(touchesOthers(plan, "keel", new Set(["traefik"]))).toBe(true)
  expect(touchesOthers(plan, "keel", new Set())).toBe(false)
})
