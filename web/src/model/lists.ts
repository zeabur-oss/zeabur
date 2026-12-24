/** Rows past which a list gets a filter and a bounded frame. */
const LONG_LIST = 15

export const isLongList = (rows: number, at = LONG_LIST) => rows > at

/** `items` in order, in parts of at most `size`. */
export const inParts = <T>(items: T[], size: number) =>
  Array.from({ length: Math.ceil(items.length / size) }, (_, i) =>
    items.slice(i * size, (i + 1) * size),
  )
