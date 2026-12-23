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

const childOf = (node: unknown, key: string): unknown => {
  if (Array.isArray(node)) return node[Number(key)]
  return isLayer(node) ? node[key] : undefined
}

/** The value at `path` of the person's layer alone. A key indexes a list. */
export const ownValue = (layer: Layer, path: string[]) => path.reduce(childOf, layer as unknown)

/** The value at `path`: the person's layer over the catalog's. Helm replaces a list whole, so a
 * list of the layer hides each item of the catalog's. */
export function valueAt(layer: Layer, catalog: Layer, path: string[]): unknown {
  const [key, ...rest] = path
  if (key === undefined) return undefined
  const own = childOf(layer, key) ?? undefined
  const base = childOf(catalog, key)
  if (own === undefined) return rest.reduce(childOf, base)
  if (rest.length > 0 && isLayer(own) && isLayer(base)) return valueAt(own, base, rest)
  return rest.reduce(childOf, own)
}

/** The value that holds at `path` when the person's own value there is taken out. */
export function valueWithoutOwn(layer: Layer, catalog: Layer, path: string[]) {
  const rest = ownValue(layer, path) == null ? layer : withValue(layer, catalog, path, undefined)
  return valueAt(rest, catalog, path)
}

/** `layer` with `value` at `path`, making the maps on the way. A list on the way that the layer
 * lacks is the catalog's, whole, as Helm replaces it. An `undefined` value takes the key out, and
 * the maps it leaves empty. In a list of the layer it puts the catalog's value back, and takes
 * out a list that is the catalog's again. */
export const withValue = (layer: Layer, catalog: Layer, path: string[], value: unknown): Layer =>
  (placed(layer, catalog, path, value) ?? {}) as Layer

function placed(node: unknown, catalog: unknown, path: string[], value: unknown): unknown {
  const [key, ...rest] = path
  if (key === undefined) return value
  if (Array.isArray(node ?? catalog)) return placedInList(node, catalog, path, value)
  const map = isLayer(node) ? node : {}
  const child = placed(map[key], childOf(catalog, key), rest, value)
  if (child !== undefined) return { ...map, [key]: child }
  const { [key]: _, ...others } = map
  return Object.keys(others).length > 0 ? others : undefined
}

function placedInList(node: unknown, catalog: unknown, path: string[], value: unknown): unknown {
  const [key, ...rest] = path
  const index = Number(key)
  const set = value ?? path.reduce(childOf, catalog)
  const own = (node ?? catalog) as unknown[]
  // A list of the layer that is too short takes the catalog's items up to the index.
  const missing =
    Array.isArray(catalog) && set !== undefined ? catalog.slice(own.length, index + 1) : []
  const list = [...own, ...missing].map((item, i) =>
    i === index ? (placed(item, undefined, rest, set) ?? {}) : item,
  )
  return JSON.stringify(list) === JSON.stringify(catalog) ? undefined : list
}
