// A release's `settings` may hold a list of `format: namespace` strings, such as SeaweedFS
// Operator's `watchNamespaces`. Zeabur draws a namespace picker for each.
type Layer = Record<string, unknown>

export const isLayer = (value: unknown): value is Layer =>
  typeof value === "object" && value !== null && !Array.isArray(value)

export type NamespaceSetting = { path: string[]; description?: string }

/** Each list of `format: namespace` strings in `schema`, through `properties`. */
export function namespaceSettings(schema: Layer, path: string[] = []): NamespaceSetting[] {
  const items = isLayer(schema.items) ? schema.items : undefined
  if (schema.type === "array" && items?.format === "namespace") {
    const description = [schema.description, items.description].find(
      (d): d is string => typeof d === "string",
    )
    return [{ path, description }]
  }
  const properties = isLayer(schema.properties) ? schema.properties : {}
  return Object.entries(properties).flatMap(([key, child]) =>
    isLayer(child) ? namespaceSettings(child, [...path, key]) : [],
  )
}

const at = (layer: Layer, path: string[]): unknown =>
  path.reduce<unknown>((node, key) => (isLayer(node) ? node[key] : undefined), layer)

/** The names at `path`: the person's layer, else the catalog's. Helm replaces a list whole. */
export function namesAt(layer: Layer, catalog: Layer, path: string[]): string[] {
  const value = at(layer, path) ?? at(catalog, path)
  return Array.isArray(value) ? value.filter((n): n is string => typeof n === "string") : []
}

/** `layer` with `value` at `path`, making the maps on the way. */
export function withValue(layer: Layer, path: string[], value: unknown): Layer {
  const [key, ...rest] = path
  if (key === undefined) return layer
  if (rest.length === 0) return { ...layer, [key]: value }
  return { ...layer, [key]: withValue(isLayer(layer[key]) ? layer[key] : {}, rest, value) }
}
