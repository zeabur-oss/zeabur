// An object's `status` as `kubectl describe` reads it: conditions first, short fields as pairs,
// the rest as YAML.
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
  /** What does not fit on one line, when anything. */
  nested?: Record<string, unknown>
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

/** `value` on one line for each scalar, unless it is nested deeper. */
function asFields(key: string, value: unknown): [string, string][] | undefined {
  if (isScalar(value)) return [[key, String(value)]]
  if (Array.isArray(value))
    return value.every(isScalar) ? [[key, value.map(String).join(", ")]] : undefined
  if (!isMap(value) || !Object.values(value).every(isScalar)) return undefined
  return Object.entries(value).map(([inner, scalar]) => [`${key}.${inner}`, String(scalar)])
}

export function statusParts(status: Record<string, unknown> | null | undefined): StatusParts {
  const parts: StatusParts = { conditions: [], fields: [] }
  const nested: Record<string, unknown> = {}
  const keys = Object.keys(status ?? {}).toSorted((a, b) =>
    a === "phase" ? -1 : b === "phase" ? 1 : 0,
  )
  for (const key of keys) {
    const value = status?.[key]
    if (isEmpty(value)) continue
    const conditions = key === "conditions" ? asConditions(value) : undefined
    const fields = conditions ? [] : asFields(key, value)
    if (conditions) parts.conditions = conditions
    if (fields) parts.fields.push(...fields)
    else nested[key] = value
  }
  if (Object.keys(nested).length > 0) parts.nested = nested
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
