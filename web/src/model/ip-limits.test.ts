import { describe, expect, test } from "bun:test"

import {
  allowChange,
  egressChange,
  isAddress,
  isUnchanged,
  problemOf,
  sourceRangeOf,
  splitAddresses,
} from "./ip-limits"

describe("addresses typed by a person", () => {
  test("lines, commas and spaces separate entries, each once", () => {
    expect(splitAddresses("10.0.0.1\n10.0.1.0/24, 10.0.0.1  ::1")).toStrictEqual([
      "10.0.0.1",
      "10.0.1.0/24",
      "::1",
    ])
  })

  test("an address or a CIDR range passes; a name or a range too long does not", () => {
    for (const ok of ["203.0.113.7", "203.0.113.0/24", "2001:db8::/32", "::1"])
      expect(isAddress(ok)).toBe(true)
    for (const bad of [
      "example.com",
      "10.0.0.256",
      "10.0.0.0/33",
      "2001:db8::/129",
      "10.0.0.0/",
      "/24",
    ])
      expect(isAddress(bad)).toBe(false)
  })
})

describe("what Zeabur wrote, read back from the object's YAML", () => {
  test("a middleware's source range, as a block or a flow list, stops at the next key", () => {
    const block =
      "spec:\n  ipAllowList:\n    sourceRange:\n    - 203.0.113.0/24\n    - 198.51.100.7\n    ipStrategy:\n      depth: 1\n"
    expect(sourceRangeOf(block)).toStrictEqual(["203.0.113.0/24", "198.51.100.7"])
    expect(
      sourceRangeOf("spec:\n  ipAllowList:\n    sourceRange: [203.0.113.0/24, '198.51.100.7']\n"),
    ).toStrictEqual(["203.0.113.0/24", "198.51.100.7"])
    expect(sourceRangeOf(undefined)).toStrictEqual([])
  })
})

describe("the form of a limit", () => {
  const was = { on: true, cidrs: ["10.0.0.0/8"] }

  test("domains need an address; pods may have none, which leaves the project and DNS", () => {
    expect(problemOf("in", true, [])).toBe("none")
    expect(problemOf("out", true, [])).toBeUndefined()
    expect(problemOf("out", true, ["example.com"])).toBe("bad")
    expect(problemOf("in", false, [])).toBeUndefined()
  })

  test("the same addresses, or off when off, change nothing", () => {
    expect(isUnchanged(was, true, ["10.0.0.0/8"])).toBe(true)
    expect(isUnchanged(was, true, ["10.1.0.0/16"])).toBe(false)
    expect(isUnchanged({ on: false, cidrs: [] }, false, [])).toBe(true)
    expect(isUnchanged(was, false, [])).toBe(false)
  })

  test("turning a limit off sends no addresses", () => {
    const api = { kind: "Deployment", name: "api" } as const
    expect(allowChange("a", true, ["10.0.0.0/8"])).toStrictEqual({
      op: "ipAllow",
      route: { kind: "Ingress", name: "a" },
      enabled: true,
      cidrs: ["10.0.0.0/8"],
    })
    expect(allowChange("a", false, ["10.0.0.0/8"])).toStrictEqual({
      op: "ipAllow",
      route: { kind: "Ingress", name: "a" },
      enabled: false,
      cidrs: [],
    })
    expect(egressChange(api, false, ["10.0.0.0/8"])).toStrictEqual({
      op: "egressLimit",
      workload: api,
      enabled: false,
      cidrs: [],
    })
  })
})
