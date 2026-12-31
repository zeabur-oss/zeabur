// What the Vertical Pod Autoscaler's recommender suggests for a container, against what is typed.
import type { Schemas } from "@/api/client"
import { aboveLimit, parseAmount, type Dimension } from "@/lib/amount"
import type { TypedAmounts } from "@/model/usage-warning"

/** A suggestion that differs from what is typed: the amounts it names, and the fields with it. */
export interface Suggested {
  cpu?: string
  memory?: string
  next: Pick<TypedAmounts, "cpuRequest" | "memoryRequest">
  /** The typed maximums below it. They have to be raised before the fields can hold it. */
  raise: ("cpuLimit" | "memoryLimit")[]
  /** The memory a container of the project can have, in bytes, when that is below it. */
  exceeds?: number
}

const same = (a: string, b: string, dimension: Dimension) =>
  parseAmount(a, dimension) === parseAmount(b, dimension)

/** The suggestion for `typed`; `undefined` when there is none or the fields already hold it. */
export function suggestionFor(
  suggested: Schemas.SuggestedRequests | undefined,
  typed: TypedAmounts,
  maximum?: number,
): Suggested | undefined {
  const cpu = suggested?.cpu ?? undefined
  const memory = suggested?.memory ?? undefined
  const next = { cpuRequest: cpu ?? typed.cpuRequest, memoryRequest: memory ?? typed.memoryRequest }
  const held =
    same(next.cpuRequest, typed.cpuRequest, "cpu") &&
    same(next.memoryRequest, typed.memoryRequest, "bytes")
  if (held) return undefined
  const raise = [
    aboveLimit(next.cpuRequest, typed.cpuLimit, "cpu") && ("cpuLimit" as const),
    aboveLimit(next.memoryRequest, typed.memoryLimit, "bytes") && ("memoryLimit" as const),
  ].filter((key) => key !== false)
  const above = maximum !== undefined && (parseAmount(memory ?? "", "bytes") ?? 0) > maximum
  return { cpu, memory, next, raise, exceeds: above ? maximum : undefined }
}
