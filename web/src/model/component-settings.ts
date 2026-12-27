// The values of a chart release as a tree of maps, and the settings of its schema that a form draws.
import type { Schemas } from "@/api/client"

export type Layer = Record<string, unknown>

export const isLayer = (value: unknown): value is Layer =>
  typeof value === "object" && value !== null && !Array.isArray(value)

const text = (value: unknown) => (typeof value === "string" ? value : undefined)
const number = (value: unknown) => (typeof value === "number" ? value : undefined)

/** What a form checks of each type it has a field for. */
const checksOf: Record<string, (schema: Layer) => Schemas.InputSchema | undefined> = {
  boolean: () => ({ type: "boolean" }),
  integer: (schema) => ({
    type: "integer",
    minimum: number(schema.minimum),
    maximum: number(schema.maximum),
  }),
  string: (schema) => ({
    type: "string",
    pattern: text(schema.pattern),
    maxLength: number(schema.maxLength),
  }),
  array: ({ items }) =>
    isLayer(items) && items.type === "string"
      ? {
          type: "array",
          items: {
            type: "string",
            format: items.format === "namespace" ? "namespace" : undefined,
            pattern: text(items.pattern),
          },
        }
      : undefined,
}

/** The schema of a leaf that a form has a field for: a switch, a number, a choice, a text, or a
 * list of texts. */
function drawn(schema: Layer): Schemas.InputSchema | undefined {
  if (Array.isArray(schema.enum)) {
    const options = schema.enum.filter((option) => typeof option === "string")
    return options.length === schema.enum.length ? { type: "string", enum: options } : undefined
  }
  return checksOf[text(schema.type) ?? ""]?.(schema)
}

/** The settings of `schema` that a form draws, through `properties`, in schema order. The YAML
 * editor has the others. */
export function settingInputs(schema: Layer, path: string[] = []): Schemas.ReleaseInput[] {
  if (isLayer(schema.properties))
    return Object.entries(schema.properties).flatMap(([key, child]) =>
      isLayer(child) ? settingInputs(child, [...path, key]) : [],
    )
  const field = drawn(schema)
  if (!field || path.length === 0) return []
  const about = isLayer(schema.items) ? schema.items.description : undefined
  return [
    {
      input: {
        name: path.join("."),
        label: text(schema.title),
        description: text(schema.description) ?? text(about) ?? "",
        required: false,
        schema: field,
      },
      paths: [path],
    },
  ]
}

const childOf = (node: unknown, key: string) => (isLayer(node) ? node[key] : undefined)

/** The value at `path` of a layer, or of the catalog's values. */
export const valueIn = (values: Layer, path: string[]) => path.reduce(childOf, values as unknown)

/** Whether `path` goes into a list. Helm replaces a list whole, so a field for one item would have
 * to write all of them: the YAML editor has those. */
export const entersList = (values: Layer, path: string[]) =>
  path.some((_, i) => Array.isArray(valueIn(values, path.slice(0, i))))

/** `layer` with `value` at `path`, making the maps on the way. An `undefined` value takes the key
 * out, and the maps it leaves empty. */
export const withValue = (layer: Layer, path: string[], value: unknown): Layer =>
  (placed(layer, path, value) ?? {}) as Layer

function placed(node: unknown, path: string[], value: unknown): unknown {
  const [key, ...rest] = path
  if (key === undefined) return value
  const map = isLayer(node) ? node : {}
  const child = placed(map[key], rest, value)
  if (child !== undefined) return { ...map, [key]: child }
  const { [key]: _, ...others } = map
  return Object.keys(others).length > 0 ? others : undefined
}

/** Lists are one Helm value. Deleting a map only clears the keys the editor saw. */
export function differences(before: unknown, after: unknown, path: string[] = []): string[][] {
  if (before === after) return []
  if ((before === undefined || isLayer(before)) && (after === undefined || isLayer(after))) {
    const keys = new Set([...Object.keys(before ?? {}), ...Object.keys(after ?? {})])
    if (keys.size)
      return [...keys].flatMap((key) =>
        differences(childOf(before, key), childOf(after, key), [...path, key]),
      )
  }
  return JSON.stringify(before) === JSON.stringify(after) ? [] : [path]
}
