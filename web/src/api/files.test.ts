import { describe, test, expect } from "bun:test"

import { refreshEvery } from "./files"

describe("reading a container's files again", () => {
  test("keeps reading a stopped container until it runs", () => {
    expect(refreshEvery("notRunning", false)).toBe(3000)
  })

  test("waits for a debug container only after one was asked for", () => {
    expect(refreshEvery("none", true)).toBe(1500)
    expect(refreshEvery("none", false)).toBe(false)
  })

  test("stops once the files can be read", () => {
    expect(refreshEvery("container", true)).toBe(false)
    expect(refreshEvery("debugContainer", false)).toBe(false)
  })
})
