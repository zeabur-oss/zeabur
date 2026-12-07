import { describe, expect, test } from "bun:test"

import {
  aboveLimit,
  memoryOf,
  exactBytes,
  isAmount,
  kubeAmount,
  millicoresOf,
  parseAmount,
  podsOf,
  toKube,
} from "@/lib/amount"

describe("CPU", () => {
  test("reads Kubernetes millicores and plain cores alike", () => {
    expect(parseAmount("100m", "cpu")).toBe(0.1)
    expect(parseAmount("0.1", "cpu")).toBe(0.1)
    expect(parseAmount("0.1 cores", "cpu")).toBe(0.1)
    expect(parseAmount("1 core", "cpu")).toBe(1)
    expect(parseAmount("2 核心", "cpu")).toBe(2)
    expect(parseAmount("0.5核", "cpu")).toBe(0.5)
  })

  test("writes the Kubernetes form back", () => {
    expect(toKube("0.1 cores", "cpu")).toBe("100m")
    expect(toKube("0.25", "cpu")).toBe("250m")
    expect(toKube("2 核心", "cpu")).toBe("2")
    expect(toKube("100m", "cpu")).toBe("100m")
  })

  test("leaves text that is no amount as it is", () => {
    expect(toKube(" lots ", "cpu")).toBe("lots")
    expect(isAmount("lots", "cpu")).toBe(false)
    expect(isAmount("", "cpu")).toBe(true)
  })
})

describe("memory and storage", () => {
  test("reads Kubernetes suffixes and plain units alike", () => {
    expect(parseAmount("128Mi", "bytes")).toBe(128 * 2 ** 20)
    expect(parseAmount("128 MiB", "bytes")).toBe(128 * 2 ** 20)
    expect(parseAmount("1.5GiB", "bytes")).toBe(1.5 * 2 ** 30)
    expect(parseAmount("1k", "bytes")).toBe(1000)
  })

  test("writes the largest unit that divides the amount", () => {
    expect(toKube("5 GiB", "bytes")).toBe("5Gi")
    expect(toKube("1.5 GiB", "bytes")).toBe("1536Mi")
    expect(toKube("1500 MiB", "bytes")).toBe("1500Mi")
    expect(kubeAmount(0, "bytes")).toBe("0")
  })

  test("shows an amount exactly in a binary unit", () => {
    expect(exactBytes(1500 * 2 ** 20)).toEqual(["1500", "MiB"])
    expect(exactBytes(5 * 2 ** 30)).toEqual(["5", "GiB"])
    expect(exactBytes(100)).toEqual(["100", "B"])
  })
})

describe("a reservation above its limit", () => {
  test("is told apart in either unit", () => {
    expect(aboveLimit("512Mi", "256Mi", "bytes")).toBe(true)
    expect(aboveLimit("1 GiB", "512Mi", "bytes")).toBe(true)
    expect(aboveLimit("500m", "0.25 cores", "cpu")).toBe(true)
    expect(aboveLimit("128Mi", "256Mi", "bytes")).toBe(false)
    expect(aboveLimit("256Mi", "256Mi", "bytes")).toBe(false)
  })

  test("needs both sides to be amounts", () => {
    expect(aboveLimit("512Mi", "", "bytes")).toBe(false)
    expect(aboveLimit("", "256Mi", "bytes")).toBe(false)
    expect(aboveLimit("lots", "256Mi", "bytes")).toBe(false)
  })
})

describe("a ResourceList", () => {
  test("reads each amount the way Kubernetes writes it", () => {
    const list = { cpu: "3920m", memory: "8029384Ki", pods: "110", "ephemeral-storage": "50Gi" }
    expect(millicoresOf(list)).toBe(3920)
    expect(memoryOf(list)).toBe(8029384 * 1024)
    expect(podsOf(list)).toBe(110)
    expect(millicoresOf({ cpu: "2" })).toBe(2000)
  })

  test("reads every Kubernetes quantity form and rounds up as the server does", () => {
    expect(millicoresOf({ cpu: "1e3" })).toBe(1_000_000)
    expect(millicoresOf({ cpu: "0.1" })).toBe(100)
    expect(millicoresOf({ cpu: "1500000n" })).toBe(2)
    expect(millicoresOf({ cpu: "250u" })).toBe(1)
    expect(memoryOf({ memory: "400m" })).toBe(1)
    expect(memoryOf({ memory: "1.5Gi" })).toBe(1.5 * 2 ** 30)
    expect(memoryOf({ memory: "5E-1" })).toBe(1)
    expect(memoryOf({ memory: "128M" })).toBe(128e6)
  })

  test("has no amount for what is absent or not a quantity", () => {
    expect(millicoresOf(undefined)).toBeUndefined()
    expect(memoryOf({ cpu: "1" })).toBeUndefined()
    expect(podsOf({ pods: "many" })).toBeUndefined()
  })
})
