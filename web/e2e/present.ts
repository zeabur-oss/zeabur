/** The value of a lookup a test expects to succeed; a miss fails the test and names what is missing. */
export function present<T>(value: T | null | undefined, what = "the value"): T {
  if (value === undefined || value === null) throw new Error(`${what} is missing`)
  return value
}
