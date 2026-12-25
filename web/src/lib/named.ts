/** The item that an address or a form names: the first when it names none, and nothing when the one
 * it names is gone. */
export const named = <T>(
  items: readonly T[],
  name: string | undefined,
  nameOf: (item: T) => string,
): T | undefined => (name === undefined ? items[0] : items.find((item) => nameOf(item) === name))
