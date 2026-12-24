import { expect, test } from "bun:test"

import { join, nameOf, parentOf, stepsOf, within } from "@/lib/paths"

test("a path leads through each of its folders", () => {
  expect(stepsOf("/")).toEqual([])
  expect(stepsOf("/app/public")).toEqual([
    { path: "/app", name: "app" },
    { path: "/app/public", name: "public" },
  ])
})

test("an entry of the top folder has one `/`", () => {
  expect(join("/", "app")).toBe("/app")
  expect(parentOf("/app")).toBe("/")
  expect(nameOf("/app/a.txt")).toBe("a.txt")
})

test("a folder does not hold another whose name begins with its own", () => {
  expect(within("/data/a", "/data")).toBe(true)
  expect(within("/database", "/data")).toBe(false)
  expect(within("/data", "/")).toBe(true)
})
