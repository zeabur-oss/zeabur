// A component input can set several values in several releases.
import type { Schemas } from "@/api/client"
import { givenLayer, type Values } from "@/model/component-plan"
import { textOf, valueOf, type TemplateInput } from "@/model/inputs"

export type Layer = Record<string, unknown>
type Release = Schemas.ComponentRelease

export const isLayer = (value: unknown): value is Layer =>
  typeof value === "object" && value !== null && !Array.isArray(value)

const child = (node: unknown, key: string): unknown =>
  Array.isArray(node)
    ? node[Number(key)]
    : isLayer(node) && Object.hasOwn(node, key)
      ? node[key]
      : undefined

export const valueIn = (values: Layer, path: string[]) => path.reduce<unknown>(child, values)

// Helm replaces the outermost list. Start from its full contents and restore defaults inside it.
function placed(
  node: unknown,
  base: unknown,
  path: string[],
  value: unknown,
  inList = false,
): unknown {
  const [key, ...rest] = path
  if (key === undefined) return value === undefined && inList ? base : value
  if (value === undefined && node === undefined) return undefined
  const current = node === undefined && Array.isArray(base) ? base : node
  const list = Array.isArray(current)
  const next = placed(child(current, key), child(base, key), rest, value, inList || list)
  if (list) {
    const items = current.slice()
    items[Number(key)] = next
    return !inList && value === undefined && JSON.stringify(items) === JSON.stringify(base)
      ? undefined
      : items
  }
  const map = isLayer(current) ? current : {}
  if (next !== undefined) return { ...map, [key]: next }
  const { [key]: _, ...others } = map
  return inList || Object.keys(others).length ? others : undefined
}

export function setInput(
  release: Release,
  layer: Layer,
  input: TemplateInput,
  text: string,
): Layer {
  const value = valueOf(input.schema, text)
  const clear = text === "" || (Array.isArray(value) && !value.length)
  for (const patch of release.patches[input.name] ?? []) {
    const assigned = patch.value === "$value" ? value : patch.value
    layer = (placed(layer, release.catalog, patch.path, clear ? undefined : assigned) ??
      {}) as Layer
  }
  return layer
}

export const pathsOf = (release: Release, name: string) =>
  (release.patches[name] ?? []).filter((p) => p.value === "$value").map((p) => p.path)

export function fieldOf(releases: Release[], values: Values, input: TemplateInput) {
  const places = releases.flatMap((release) =>
    pathsOf(release, input.name).map((path) => ({ release, path })),
  )
  const first = (read: (r: Release) => Layer) =>
    places.map(({ release, path }) => valueIn(read(release), path)).find((v) => v != null)
  const given = (r: Release) => givenLayer(values, r) ?? r.layer
  const held = first(given)
  const fallback = textOf(first((r) => r.catalog) ?? input.schema.default)
  const refused = places
    .flatMap(({ release, path }) =>
      release.problems.filter(
        (p) =>
          p.summary &&
          p.at === path.join(".") &&
          textOf(valueIn(given(release), path)) === textOf(valueIn(release.layer, path)),
      ),
    )
    .at(0)
  const seaweed = places.find(({ release }) => release.component === "seaweedfs-operator")?.release
  const ownNamespace =
    seaweed &&
    input.name === "watchNamespaces" &&
    valueIn(given(seaweed), ["rbac", "clusterWide"]) === false &&
    (held == null || (Array.isArray(held) && !held.length))
  return { text: textOf(ownNamespace ? ["seaweedfs-operator"] : held), fallback, refused }
}

/** `layer` with `value` at `path`. An `undefined` value takes the key out, and the maps it leaves
 * empty. */
export const withValue = (layer: Layer, path: string[], value: unknown): Layer =>
  (placed(layer, undefined, path, value) ?? {}) as Layer

/** Lists are one Helm value. Deleting a map only clears the keys the editor saw. */
export function differences(before: unknown, after: unknown, path: string[] = []): string[][] {
  if (before === after) return []
  if ((before === undefined || isLayer(before)) && (after === undefined || isLayer(after))) {
    const keys = new Set([...Object.keys(before ?? {}), ...Object.keys(after ?? {})])
    if (keys.size)
      return [...keys].flatMap((key) =>
        differences(child(before, key), child(after, key), [...path, key]),
      )
  }
  return JSON.stringify(before) === JSON.stringify(after) ? [] : [path]
}
