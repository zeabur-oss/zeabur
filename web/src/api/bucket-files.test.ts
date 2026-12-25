import { expect, test } from "bun:test"

import { keyOf, pathOf, prefixOf } from "@/api/bucket-files"

test("a key and its path lead to each other, whatever the key holds", () => {
  for (const key of ["robots.txt", "avatars/1.png", "a//b.txt", "/leading"])
    expect(keyOf(pathOf(key))).toBe(key)
  for (const prefix of ["", "avatars/", "a//", "/"]) expect(prefixOf(pathOf(prefix))).toBe(prefix)
})

test("the bucket's top is /", () => {
  expect(pathOf("")).toBe("/")
  expect(pathOf("/")).not.toBe("/")
})
