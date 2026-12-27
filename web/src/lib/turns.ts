/** Numbers the choices of one thing. Each call is the next choice, and answers whether it is still the
 * last one, so that slow work for an earlier choice can stop. */
export function turns(): () => () => boolean {
  let last = 0
  return () => {
    const mine = ++last
    return () => mine === last
  }
}
