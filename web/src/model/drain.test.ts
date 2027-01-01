import { describe, expect, test } from "bun:test"

import {
  defaultDrain,
  drainCommand,
  hasServicePage,
  needsPermission,
  validTimeout,
} from "@/model/drain"

describe("drainCommand", () => {
  test("Zeabur's terminal pods are left out, so the drain keeps the terminal it runs in", () => {
    expect(drainCommand("vps-3", defaultDrain)).toEndWith(" --pod-selector='!zeabur.com/tools'")
  })

  test("the defaults skip DaemonSet pods and delete no emptyDir data", () => {
    expect(drainCommand("vps-3", defaultDrain)).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --pod-selector='!zeabur.com/tools'",
    )
  })

  test("force and a timeout are added when chosen", () => {
    expect(
      drainCommand("vps-3", {
        ignoreDaemonsets: false,
        deleteEmptydirData: false,
        force: true,
        timeout: "5m",
      }),
    ).toBe("kubectl drain vps-3 --force --timeout=5m --pod-selector='!zeabur.com/tools'")
  })

  test("a dry run evicts nothing, ends soon and keeps the other options", () => {
    const options = { ...defaultDrain, deleteEmptydirData: true, timeout: "1h" }
    expect(drainCommand("vps-3", options, true)).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --delete-emptydir-data --dry-run=server --timeout=10s --pod-selector='!zeabur.com/tools'",
    )
  })

  test("a timeout kubectl does not take is left out", () => {
    expect(validTimeout("5 minutes")).toBe(false)
    expect(drainCommand("vps-3", { ...defaultDrain, timeout: "5 minutes" })).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --pod-selector='!zeabur.com/tools'",
    )
  })
})

test("a move needs permission for scratch space and for a pod without a controller", () => {
  const service = (kind: string, emptyDir: boolean) => ({
    workload: { namespace: "shop", group: kind === "Pod" ? "" : "apps", kind, name: "web" },
    pods: ["web-0"],
    localDisks: [],
    budgets: [],
    conflictingBudgets: [],
    emptyDir,
  })
  const asks = (kind: string, emptyDir: boolean, allowed: Partial<typeof defaultDrain>) =>
    needsPermission([service(kind, emptyDir)], { ...defaultDrain, ...allowed })
  expect(asks("Deployment", false, {})).toBe(false)
  expect(asks("Deployment", true, {})).toBe(true)
  expect(asks("Deployment", true, { deleteEmptydirData: true })).toBe(false)
  expect(asks("Pod", false, {})).toBe(true)
  expect(asks("Pod", true, { force: true })).toBe(true)
  expect(asks("Pod", true, { force: true, deleteEmptydirData: true })).toBe(false)
})

test("only a workload of Kubernetes has a service page", () => {
  const set = { namespace: "shop", kind: "StatefulSet", name: "web" }
  expect(hasServicePage({ ...set, group: "apps" })).toBe(true)
  expect(hasServicePage({ ...set, group: "apps.kruise.io" })).toBe(false)
})
