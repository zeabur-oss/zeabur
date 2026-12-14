// The fields Zeabur draws from a release's `settings` above its values: a switch for each
// boolean and a project picker for each list of `format: namespace` strings.
type Layer = Record<string, unknown>

export type SettingField = {
  path: string[]
  kind: "boolean" | "namespaces"
  description?: string
}

const isMap = (value: unknown): value is Layer =>
  typeof value === "object" && value !== null && !Array.isArray(value)

const describe = (node: Layer) =>
  typeof node.description === "string" ? node.description : undefined

/** The booleans and namespace lists of `schema`, through `properties`, in schema order. */
export function settingFields(schema: Layer, path: string[] = []): SettingField[] {
  const items = isMap(schema.items) ? schema.items : undefined
  if (schema.type === "array" && items?.format === "namespace")
    return [{ path, kind: "namespaces", description: describe(schema) ?? describe(items) }]
  if (schema.type === "boolean" && path.length > 0)
    return [{ path, kind: "boolean", description: describe(schema) }]
  const properties = isMap(schema.properties) ? schema.properties : {}
  return Object.entries(properties).flatMap(([key, child]) =>
    isMap(child) ? settingFields(child, [...path, key]) : [],
  )
}

const at = (layer: Layer, path: string[]): unknown =>
  path.reduce<unknown>((node, key) => (isMap(node) ? node[key] : undefined), layer)

/** The value at `path`: the person's layer, else the catalog's. Helm replaces a list whole. */
export const valueAt = (layer: Layer, catalog: Layer, path: string[]) =>
  at(layer, path) ?? at(catalog, path)

/** `layer` with `value` at `path`, making the maps on the way. */
export function withValue(layer: Layer, path: string[], value: unknown): Layer {
  const [key, ...rest] = path
  if (key === undefined) return layer
  if (rest.length === 0) return { ...layer, [key]: value }
  return { ...layer, [key]: withValue(isMap(layer[key]) ? layer[key] : {}, rest, value) }
}

/** The list after checking or unchecking `name`. The first name checked brings the namespaces
 * in use with it, so a new list keeps handling them. */
export function pick(listed: string[], inUse: string[], name: string, on: boolean): string[] {
  if (!on) return listed.filter((n) => n !== name)
  const start = listed.length === 0 ? inUse : listed
  return [...new Set([...start, name])].sort()
}
