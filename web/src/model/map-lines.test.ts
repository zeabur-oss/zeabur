import { describe, expect, test } from "bun:test"

import { pathOf, routed, type Bounds, type Point } from "@/model/map-lines"

/** A box of 100 by 60 in a grid with 60 between columns and 60 between rows. */
const box = (id: string, column: number, row: number, stack = 0): Bounds => ({
  id,
  row,
  left: column * 160,
  right: column * 160 + 100,
  top: row * 220 + stack * 80,
  bottom: row * 220 + stack * 80 + 60,
})

/** Whether a line's segment runs through the inside of a box. */
const passes = (a: Point, b: Point, { left, right, top, bottom }: Bounds) =>
  Math.max(a[0], b[0]) > left &&
  Math.min(a[0], b[0]) < right &&
  Math.max(a[1], b[1]) > top &&
  Math.min(a[1], b[1]) < bottom

describe("the lines of a map", () => {
  const boxes = [
    box("domain", 0, 0),
    box("second domain", 0, 0, 1),
    box("address", 1, 0),
    box("root", 2, 0),
    box("pods", 3, 0),
    ...[0, 1, 2, 3].map((n) => box(`near ${n}`, n, 1)),
    ...[0, 1, 2, 3].map((n) => box(`far ${n}`, n, 2)),
  ]
  const all = boxes.flatMap(({ id: from }) =>
    boxes.filter(({ id }) => id !== from).map(({ id: to }) => ({ from, to })),
  )

  test("run beside the boxes, never over one", () => {
    const over = routed(boxes, all).flatMap(({ from, to, points }) =>
      points
        .slice(1)
        .flatMap((point, i) =>
          boxes
            .filter((b) => passes(points[i] ?? point, point, b))
            .map((b) => `${from} > ${to} over ${b.id}`),
        ),
    )
    expect(over).toEqual([])
  })

  test("stay inside the map", () => {
    const xs = routed(boxes, all).flatMap(({ points }) => points.map(([x]) => x))
    expect(Math.min(...xs)).toBeGreaterThanOrEqual(0)
    expect(Math.max(...xs)).toBeLessThanOrEqual(Math.max(...boxes.map((b) => b.right)))
  })

  test("start and end at the edge of their boxes", () => {
    const line = routed(boxes, [{ from: "root", to: "near 0" }])[0]
    expect(line?.points[0]).toEqual([370, 60])
    expect(line?.points.at(-1)).toEqual([50, 220])
  })

  test("end at the box a relation points to, also when that stands above", () => {
    const [line] = routed(boxes, [{ from: "near 0", to: "root" }])
    expect(line?.points.at(-1)).toEqual([370, 60])
  })

  test("of two boxes do not share a track", () => {
    const [a, b] = routed(boxes, [
      { from: "address", to: "near 3" },
      { from: "root", to: "near 0" },
    ])
    expect(a?.points[1]?.[1]).not.toBe(b?.points[1]?.[1])
  })

  test("leave out a box that is not on the map", () => {
    expect(routed(boxes, [{ from: "root", to: "gone" }])).toEqual([])
  })
})

test("a path turns its corners round and skips a point it already stands on", () => {
  expect(
    pathOf(
      [
        [0, 0],
        [0, 0],
        [20, 0],
        [20, 20],
      ],
      5,
    ),
  ).toBe("M0 0L15 0Q20 0 20 5L20 20")
})
