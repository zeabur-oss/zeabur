import { describe, expect, test } from "bun:test"

import { defaultDrain, drainCommand, validTimeout } from "@/model/drain"

describe("drainCommand", () => {
  test("the defaults skip DaemonSet pods and allow emptyDir data to go", () => {
    expect(drainCommand("vps-3", defaultDrain)).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --delete-emptydir-data",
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
    ).toBe("kubectl drain vps-3 --force --timeout=5m")
  })

  test("a timeout kubectl does not take is left out", () => {
    expect(validTimeout("5 minutes")).toBe(false)
    expect(drainCommand("vps-3", { ...defaultDrain, timeout: "5 minutes" })).toBe(
      "kubectl drain vps-3 --ignore-daemonsets --delete-emptydir-data",
    )
  })
})
