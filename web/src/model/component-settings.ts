// The fields Zeabur draws from a release's `settings` above its values: a switch for each
// boolean and a namespace picker for each list of `format: namespace` strings.
type Layer = Record<string, unknown>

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

const at = (layer: Layer, path: string[]): unknown =>
  path.reduce<unknown>((node, key) => (isLayer(node) ? node[key] : undefined), layer)

/** The value at `path`: the person's layer, else the catalog's. Helm replaces a list whole. */
export const valueAt = (layer: Layer, catalog: Layer, path: string[]) =>
  at(layer, path) ?? at(catalog, path)

/** `layer` with `value` at `path`, making the maps on the way. */
export function withValue(layer: Layer, path: string[], value: unknown): Layer {
  const [key, ...rest] = path
  if (key === undefined) return layer
  if (rest.length === 0) return { ...layer, [key]: value }
  return { ...layer, [key]: withValue(isLayer(layer[key]) ? layer[key] : {}, rest, value) }
}
