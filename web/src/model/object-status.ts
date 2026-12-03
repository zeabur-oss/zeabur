// An object's `status` as `kubectl describe` reads it: conditions first, then the fields that fit
// on one line. The rest is only in the YAML tab.
import type { Health } from "@/model/service"

export interface Condition {
  type: string
  status: string
  reason?: string
  message?: string
  lastTransitionTime?: string
}

export interface StatusParts {
  conditions: Condition[]
  /** `phase`, `replicas`, `capacity.storage`: scalars, lists of scalars and maps of scalars. */
  fields: [string, string][]
}

type Scalar = string | number | boolean | null

const isScalar = (value: unknown): value is Scalar =>
  value === null || ["string", "number", "boolean"].includes(typeof value)

const isMap = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value)

const isEmpty = (value: unknown) =>
  value === null ||
  value === "" ||
  (Array.isArray(value) && value.length === 0) ||
  (isMap(value) && Object.keys(value).length === 0)

function asConditions(value: unknown): Condition[] | undefined {
  if (!Array.isArray(value)) return undefined
  const all = value.every(
    (c) => isMap(c) && typeof c.type === "string" && typeof c.status === "string",
  )
  return all ? (value as Condition[]) : undefined
}

export function statusParts(status: Record<string, unknown> | null | undefined): StatusParts {
  const parts: StatusParts = { conditions: [], fields: [] }
  const keys = Object.keys(status ?? {}).toSorted((a, b) =>
    a === "phase" ? -1 : b === "phase" ? 1 : 0,
  )
  for (const key of keys) {
    const value = status?.[key]
    if (isEmpty(value)) continue
    const conditions = key === "conditions" ? asConditions(value) : undefined
    if (conditions) parts.conditions = conditions
    else if (isScalar(value)) parts.fields.push([key, String(value)])
    else if (Array.isArray(value) && value.every(isScalar))
      parts.fields.push([key, value.map(String).join(", ")])
    else if (isMap(value) && Object.values(value).every(isScalar))
      for (const [inner, scalar] of Object.entries(value))
        parts.fields.push([`${key}.${inner}`, String(scalar)])
  }
  return parts
}

/** Conditions whose `True` is the bad news. */
const negative = /(Failure|Failed|Pressure|Unavailable|Stalled|Degraded|Error|Limited)$/

/**
 * What a condition says, as kstatus reads the ones it knows (`Stalled` fails, `Reconciling` is
 * in progress, a `Ready` that is not `True` is not there yet) and, for the rest, by the
 * condition's name. `failed` is the type of the condition that the server's readiness answer
 * names as the failure.
 */
export function conditionHealth({ type, status }: Condition, failed?: string | null): Health {
  if (status !== "True" && status !== "False") return "idle"
  if (type === "Reconciling") return status === "True" ? "progress" : "ok"
  if (type === failed) return "warn"
  return (status === "True") !== negative.test(type) ? "ok" : "warn"
}
