// The JSON Schema of a kind as the cluster describes it (`GET /schemas/...`), read for the fields
// of an object: what a field is, which fields sit beside it, and what it may hold.

export interface Schema {
  $ref?: string
  type?: string
  format?: string
  description?: string
  enum?: unknown[]
  required?: string[]
  properties?: Record<string, Schema>
  additionalProperties?: boolean | Schema
  items?: Schema
  allOf?: Schema[]
  anyOf?: Schema[]
  oneOf?: Schema[]
  "x-kubernetes-int-or-string"?: boolean
  "x-kubernetes-preserve-unknown-fields"?: boolean
}

export interface KindSchema extends Schema {
  $defs?: Record<string, Schema>
}

/** A field name, or `null` for an item of a list. */
export type Step = string | null

/** A schema with its references followed, and the name of the last definition it came from
 * (`io.k8s.api.core.v1.SecretKeySelector`). */
export interface Field {
  schema: Schema
  definition?: string
}

const REFERENCE = "#/$defs/"
/** A definition may refer to another; more than this is a loop. */
const HOPS = 8

/** `schema` with its reference followed. The description beside the reference is the field's own. */
export function resolve(root: KindSchema, schema: Schema): Field {
  let at = schema
  let definition: string | undefined
  let description = schema.description
  for (let hop = 0; hop < HOPS; hop++) {
    const reference = at.$ref ?? (at.allOf?.length === 1 ? at.allOf[0]?.$ref : undefined)
    if (!reference?.startsWith(REFERENCE)) break
    const name = reference.slice(REFERENCE.length)
    const next = root.$defs?.[name]
    if (!next) break
    definition = name
    description ??= next.description
    at = next
  }
  return { schema: description === at.description ? at : { ...at, description }, definition }
}

/** The field at `path` of the kind's object; `undefined` where the schema names none. */
export function fieldAt(root: KindSchema, path: readonly Step[]): Field | undefined {
  let field: Field | undefined = resolve(root, root)
  for (const step of path) {
    if (!field) return undefined
    const { schema }: Field = field
    const next: Schema | undefined =
      step === null
        ? schema.items
        : (schema.properties?.[step] ??
          (typeof schema.additionalProperties === "object"
            ? schema.additionalProperties
            : undefined))
    field = next && resolve(root, next)
  }
  return field
}

/** Whether a mapping may hold a field that the schema does not name. */
export const isOpen = (schema: Schema) =>
  schema["x-kubernetes-preserve-unknown-fields"] === true ||
  !schema.properties ||
  schema.additionalProperties === true ||
  typeof schema.additionalProperties === "object" ||
  schema.anyOf !== undefined ||
  schema.oneOf !== undefined ||
  (schema.allOf?.length ?? 0) > 1

export type ValueType = "object" | "array" | "string" | "integer" | "number" | "boolean"
const valueTypes: readonly string[] = [
  "object",
  "array",
  "string",
  "integer",
  "number",
  "boolean",
] satisfies ValueType[]

/** kube-apiserver reads a number as a quantity too, and its schema does not say so. */
const QUANTITY = "io.k8s.apimachinery.pkg.api.resource.Quantity"

/** The one type a field holds; `undefined` when it holds more than one or the schema does not
 * say. */
export function typeOf({ schema, definition }: Field): ValueType | undefined {
  if (
    definition === QUANTITY ||
    schema["x-kubernetes-int-or-string"] ||
    schema.format === "int-or-string" ||
    schema.oneOf ||
    schema.anyOf
  )
    return undefined
  return valueTypes.includes(schema.type ?? "") ? (schema.type as ValueType) : undefined
}

const plainValue = (value: unknown): value is string | number | boolean =>
  typeof value === "string" || typeof value === "number" || typeof value === "boolean"

/** The only values a field takes, as written in YAML. */
export function valuesOf(field: Field): string[] {
  const { schema } = field
  if (schema.enum) return schema.enum.filter(plainValue).map(String)
  return typeOf(field) === "boolean" ? ["true", "false"] : []
}

/** The kind that a field names an object of. */
export type NamedKind = "Secret" | "ConfigMap" | "Service"

// The definitions of Kubernetes whose field is the name of an object in the same project. A
// certificate's Secret (`IngressTLS`) is left out: cert-manager makes it after the Ingress.
const naming: Record<string, { field: string; kind: NamedKind }> = {
  "io.k8s.api.core.v1.SecretKeySelector": { field: "name", kind: "Secret" },
  "io.k8s.api.core.v1.SecretEnvSource": { field: "name", kind: "Secret" },
  "io.k8s.api.core.v1.SecretProjection": { field: "name", kind: "Secret" },
  "io.k8s.api.core.v1.SecretVolumeSource": { field: "secretName", kind: "Secret" },
  "io.k8s.api.core.v1.ConfigMapKeySelector": { field: "name", kind: "ConfigMap" },
  "io.k8s.api.core.v1.ConfigMapEnvSource": { field: "name", kind: "ConfigMap" },
  "io.k8s.api.core.v1.ConfigMapProjection": { field: "name", kind: "ConfigMap" },
  "io.k8s.api.core.v1.ConfigMapVolumeSource": { field: "name", kind: "ConfigMap" },
  "io.k8s.api.networking.v1.IngressServiceBackend": { field: "name", kind: "Service" },
}

/** The field of `definition` that names an object, and the object's kind. */
export const namingField = (definition: string | undefined) =>
  definition ? naming[definition] : undefined

/** The names closest to a mistyped one: at most two edits, and fewer than a third of it. */
export function nearest(typed: string, names: readonly string[]): string | undefined {
  const limit = Math.min(2, Math.floor(typed.length / 3))
  let best: { name: string; distance: number } | undefined
  for (const name of names) {
    if (Math.abs(name.length - typed.length) > limit && name.toLowerCase() !== typed.toLowerCase())
      continue
    const distance =
      name.toLowerCase() === typed.toLowerCase() ? 0 : editDistance(typed, name, limit)
    if (distance <= limit && (!best || distance < best.distance)) best = { name, distance }
  }
  return best?.name
}

/** The Levenshtein distance between two words, or more than `limit`. */
function editDistance(a: string, b: string, limit: number): number {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i)
  for (let i = 1; i <= a.length; i++) {
    const next = [i]
    for (let j = 1; j <= b.length; j++)
      next.push(
        Math.min(
          (row[j] ?? 0) + 1,
          (next[j - 1] ?? 0) + 1,
          (row[j - 1] ?? 0) + (a[i - 1] === b[j - 1] ? 0 : 1),
        ),
      )
    if (Math.min(...next) > limit) return limit + 1
    row = next
  }
  return row[b.length] ?? limit + 1
}
