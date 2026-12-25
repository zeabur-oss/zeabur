import { expect, test } from "bun:test"

import { inParts } from "@/model/lists"

test("a list is cut into parts of at most the size, in order", () => {
  expect(inParts([1, 2, 3, 4, 5], 2)).toEqual([[1, 2], [3, 4], [5]])
  expect(inParts([1, 2], 2)).toEqual([[1, 2]])
  expect(inParts([], 2)).toEqual([])
})
