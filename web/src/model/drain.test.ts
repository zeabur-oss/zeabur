import { describe, expect, test } from "bun:test"

import { defaultDrain, drainCommand, validTimeout } from "@/model/drain"

describe("drainCommand", () => {
  test("Zeabur's terminal pods are left out, so the drain keeps the terminal it runs in", () => {
    expect(drainCommand("vps-3", defaultDrain)).toEndWith(" --pod-selector='!zeabur.com/tools'")
  })

  test("the defaults skip DaemonSet pods and allow emptyDir data to go", () => {
    expect(drainCommand("vps-3", defaultDrain)).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --delete-emptydir-data --pod-selector='!zeabur.com/tools'",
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

  test("a timeout kubectl does not take is left out", () => {
    expect(validTimeout("5 minutes")).toBe(false)
    expect(drainCommand("vps-3", { ...defaultDrain, timeout: "5 minutes" })).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --delete-emptydir-data --pod-selector='!zeabur.com/tools'",
    )
  })
})
