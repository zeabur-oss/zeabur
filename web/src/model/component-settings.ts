// The fields Zeabur draws from a release's `settings` above its values: a switch for each
// boolean and a namespace picker for each list of `format: namespace` strings.
export type Layer = Record<string, unknown>

export const isLayer = (value: unknown): value is Layer =>
  typeof value === "object" && value !== null && !Array.isArray(value)

export type SettingField = {
  path: string[]
  kind: "boolean" | "namespaces"
  description?: string
}

const describe = (...nodes: Layer[]) =>
  nodes.map((n) => n.description).find((d): d is string => typeof d === "string")

/** The booleans and namespace lists of `schema`, through `properties`, in schema order. */
export function settingFields(schema: Layer, path: string[] = []): SettingField[] {
  const items = isLayer(schema.items) ? schema.items : undefined
  if (schema.type === "array" && items?.format === "namespace")
    return [{ path, kind: "namespaces", description: describe(schema, items) }]
  if (schema.type === "boolean" && path.length > 0)
    return [{ path, kind: "boolean", description: describe(schema) }]
  const properties = isLayer(schema.properties) ? schema.properties : {}
  return Object.entries(properties).flatMap(([key, child]) =>
    isLayer(child) ? settingFields(child, [...path, key]) : [],
  )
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
