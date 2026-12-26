// The lines of an object map. Boxes stand in rows; a line leaves its box, runs in the space between
// rows and columns, and enters the other box, so that it never passes over a box. The lines of each
// box have a track of their own in that space, so that two that meet are of the same box.

export interface Rect {
  left: number
  right: number
  top: number
  bottom: number
}

/** A box as it is laid out: its row, and in the first row its column. */
export interface Bounds extends Rect {
  id: string
  /** 0 for the path of a request, then the rows of what the root uses. */
  row: number
}

export interface Line {
  from: string
  to: string
}

export type Point = readonly [x: number, y: number]

/** Between two tracks, in pixels. */
const TRACK = 6
/** From the edge of a box to the first track beside it. */
const CLEAR = 10

const centerX = (box: Rect) => (box.left + box.right) / 2
const centerY = (box: Rect) => (box.top + box.bottom) / 2

/** The points of each line between two boxes of `boxes`. */
export function routed(boxes: readonly Bounds[], lines: readonly Line[]) {
  const boxOf = new Map(boxes.map((box) => [box.id, box]))
  const tracks = new Map<string, number>()
  const trackOf = (id: string) => {
    const track = tracks.get(id) ?? tracks.size
    tracks.set(id, track)
    return (track % 4) * TRACK
  }
  return lines.flatMap(({ from, to }) => {
    const a = boxOf.get(from)
    const b = boxOf.get(to)
    if (!a || !b) return []
    const points =
      a.row === 0 && b.row === 0 ? across(a, b, boxes, trackOf) : between(a, b, boxes, trackOf)
    return points ? [{ from, to, points }] : []
  })
}

type Tracks = (id: string) => number

/** The first track above a row. */
const above = (boxes: readonly Bounds[], row: number, track: number) =>
  Math.min(...boxes.filter((box) => box.row === row).map((box) => box.top)) - CLEAR - track

/** From one column of the path to another. Two boxes of one column have no line: the text of the
 * one that was made names the other. */
function across(
  a: Bounds,
  b: Bounds,
  boxes: readonly Bounds[],
  trackOf: Tracks,
): Point[] | undefined {
  if (a.left === b.left) return undefined
  const [start, end] = a.left < b.left ? [a, b] : [b, a]
  const track = trackOf(start.id)
  const x = end.left - CLEAR - track
  const points: Point[] = [[start.right, centerY(start)]]
  const apart = boxes.some((box) => box.row === 0 && box.left > start.right && box.right < end.left)
  if (apart) {
    const out = start.right + CLEAR + track
    const over = above(boxes, 0, track)
    points.push([out, centerY(start)], [out, over], [x, over])
  } else points.push([x, centerY(start)])
  points.push([x, centerY(end)], [end.left, centerY(end)])
  return a === start ? points : points.toReversed()
}

/** From a box to one of another row, or between two that the root uses. */
function between(a: Bounds, b: Bounds, boxes: readonly Bounds[], trackOf: Tracks): Point[] {
  const [upper, lower] = a.row <= b.row ? [a, b] : [b, a]
  const track = trackOf(upper.id)
  const points = [...leaving(upper, lower, boxes, track)]
  if (lower.row > upper.row + 1) {
    // Beside its column; the first one has only the space on its right.
    const first = lower.left <= Math.min(...boxes.map((box) => box.left))
    const x = first ? lower.right + CLEAR + track : lower.left - CLEAR - track
    points.push([x, above(boxes, upper.row + 1, track)], [x, above(boxes, lower.row, track)])
  }
  points.push([centerX(lower), above(boxes, lower.row, track)], [centerX(lower), lower.top])
  return a === upper ? points : points.toReversed()
}

/** From the upper box to the space above the next row, or above its own when both stand in it. */
function leaving(upper: Bounds, lower: Bounds, boxes: readonly Bounds[], track: number): Point[] {
  const x = centerX(upper)
  if (upper.row === lower.row)
    return [
      [x, upper.top],
      [x, above(boxes, upper.row, track)],
    ]
  const next = above(boxes, upper.row + 1, track)
  const covered = boxes.some(
    (box) => box.row === upper.row && box.left === upper.left && box.top > upper.top,
  )
  if (!covered)
    return [
      [x, upper.bottom],
      [x, next],
    ]
  const out = upper.right + CLEAR + track
  return [
    [upper.right, centerY(upper)],
    [out, centerY(upper)],
    [out, next],
  ]
}

/** An SVG path with rounded corners. */
export function pathOf(points: readonly Point[], radius = 6): string {
  const [first, ...rest] = points.filter((p, i) => i === 0 || !same(p, points[i - 1]))
  if (!first) return ""
  let path = `M${first[0]} ${first[1]}`
  rest.forEach((corner, i) => {
    const before = i === 0 ? first : rest[i - 1]
    const next = rest[i + 1]
    if (!before || !next) {
      path += `L${corner[0]} ${corner[1]}`
      return
    }
    const [enter, leave] = [toward(corner, before, radius), toward(corner, next, radius)]
    path += `L${enter[0]} ${enter[1]}Q${corner[0]} ${corner[1]} ${leave[0]} ${leave[1]}`
  })
  return path
}

const same = (a: Point, b: Point | undefined) => b !== undefined && a[0] === b[0] && a[1] === b[1]

/** `radius` from `corner` to `other`, at most half the way. */
function toward(corner: Point, other: Point, radius: number): Point {
  const length = Math.hypot(other[0] - corner[0], other[1] - corner[1])
  const share = length === 0 ? 0 : Math.min(radius, length / 2) / length
  return [corner[0] + (other[0] - corner[0]) * share, corner[1] + (other[1] - corner[1]) * share]
}

/** The head of the arrow at the end of a line. */
export function headOf(points: readonly Point[], size = 4): string {
  const end = points.at(-1)
  const before = points.findLast((p) => !same(p, end))
  if (!end || !before) return ""
  const [dx, dy] = [Math.sign(end[0] - before[0]), Math.sign(end[1] - before[1])]
  const back = [end[0] - dx * size, end[1] - dy * size] as const
  return `M${back[0] - dy * size} ${back[1] - dx * size}L${end[0]} ${end[1]}L${back[0] + dy * size} ${back[1] + dx * size}`
}
