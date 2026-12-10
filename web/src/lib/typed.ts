import { useState } from "react"

/** A form's fields: `starting` until the person changes them, and a setter that merges a patch.
 * A starting value read later, such as from a query, shows until that field is typed. */
export function useTyped<T extends object>(starting: T) {
  const [typed, setTyped] = useState<Partial<T>>({})
  const set = (patch: Partial<T>) => setTyped((t) => ({ ...t, ...patch }))
  return [{ ...starting, ...typed }, set] as const
}
