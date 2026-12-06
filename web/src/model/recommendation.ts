// What the Vertical Pod Autoscaler's recommender suggests for a container, against what is typed.
import type { Schemas } from "@/api/client"
import { parseAmount, type Dimension } from "@/lib/amount"

/** A container's reserved CPU and memory, as typed. */
export interface Requests {
  cpuRequest: string
  memoryRequest: string
}

/** A suggestion that differs from what is typed: the amounts it names, and the fields with it. */
export interface Suggested {
  cpu?: string
  memory?: string
  next: Requests
}

const same = (a: string, b: string, dimension: Dimension) =>
  parseAmount(a, dimension) === parseAmount(b, dimension)

/** The suggestion for `typed`; `undefined` when there is none or the fields already hold it. */
export function suggestionFor(
  suggested: Schemas.SuggestedRequests | undefined,
  typed: Requests,
): Suggested | undefined {
  const cpu = suggested?.cpu ?? undefined
  const memory = suggested?.memory ?? undefined
  const next = { cpuRequest: cpu ?? typed.cpuRequest, memoryRequest: memory ?? typed.memoryRequest }
  const held =
    same(next.cpuRequest, typed.cpuRequest, "cpu") &&
    same(next.memoryRequest, typed.memoryRequest, "bytes")
  return held ? undefined : { cpu, memory, next }
}
