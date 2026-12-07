import { describe, expect, test } from "bun:test"

import { gateOf, objectPermission, projectPermission } from "@/components/gate"

describe("closing an action by kube-apiserver's answers", () => {
  test("only a denial closes it, and says whom to ask", () => {
    expect(gateOf("deploy", { allowed: true }, "project")).toStrictEqual({ open: true })
    expect(gateOf("deploy", { allowed: false }, "project")).toStrictEqual({ open: true })
    expect(gateOf("deploy", undefined, "project")).toStrictEqual({ open: true })
    expect(gateOf("changeNodes", { allowed: false, denied: true }, "cluster")).toStrictEqual({
      open: false,
      action: "changeNodes",
      ask: "cluster",
    })
  })

  test("a read-only project closes its changes, and an incomplete review leaves them open", () => {
    expect(gateOf("changeServices", projectPermission(true), "project").open).toBe(false)
    expect(gateOf("changeServices", projectPermission(false), "project").open).toBe(true)
    expect(gateOf("changeServices", projectPermission(undefined), "project").open).toBe(true)
  })

  test("an object's Edit and Delete follow the project and the object's own review", () => {
    const cases = [
      { readOnly: true, own: { allowed: true }, open: false },
      { readOnly: false, own: { allowed: false, denied: true }, open: false },
      { readOnly: false, own: { allowed: true }, open: true },
      { readOnly: null, own: { allowed: false }, open: true },
      { readOnly: undefined, own: undefined, open: true },
    ] as const
    for (const c of cases)
      expect(gateOf("changeObject", objectPermission(c.readOnly, c.own), "project").open).toBe(
        c.open,
      )
  })
})
