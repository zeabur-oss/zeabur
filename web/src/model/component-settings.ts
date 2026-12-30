// A component input can set several values in several releases.
import type { Schemas } from "@/api/client"
import { type Fields, givenLayer, isUpgrade, type Values } from "@/model/component-plan"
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

// Helm replaces the outermost list, so a change inside one starts from its full contents.
const startOf = (node: unknown, base: unknown) =>
  node === undefined && Array.isArray(base) ? base : node

function placed(node: unknown, base: unknown, path: string[], value: unknown): unknown {
  const [key, ...rest] = path
  if (key === undefined) return value
  if (value === undefined && node === undefined) return undefined
  const current = startOf(node, base)
  if (Array.isArray(current)) {
    const items = placedInList(current, base, path, value)
    return value === undefined && sameJson(items, base) ? undefined : items
  }
  const map = withKey(current, key, placed(child(current, key), child(base, key), rest, value))
  return Object.keys(map).length ? map : undefined
}

// Inside a list, a cleared value gets its default back.
function placedInList(node: unknown, base: unknown, path: string[], value: unknown): unknown {
  const [key, ...rest] = path
  if (key === undefined) return value === undefined ? base : value
  if (value === undefined && node === undefined) return undefined
  const current = startOf(node, base)
  const next = placedInList(child(current, key), child(base, key), rest, value)
  return Array.isArray(current) ? withItem(current, Number(key), next) : withKey(current, key, next)
}

const sameJson = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

function withItem(list: unknown[], index: number, value: unknown): unknown[] {
  const items = list.slice()
  items[index] = value
  return items
}

function withKey(node: unknown, key: string, value: unknown): Layer {
  const map = isLayer(node) ? node : {}
  const { [key]: _, ...others } = map
  return value === undefined ? others : { ...map, [key]: value }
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
  const effective = places.map(
    ({ release, path }) => valueIn(given(release), path) ?? valueIn(release.catalog, path),
  )
  const mixed = effective.some((value) => !sameJson(value, effective[0]))
  const held = first(given)
  const fallback = textOf(first((r) => r.catalog) ?? input.schema.default)
  const refused = places
    .flatMap(({ release, path }) =>
      release.problems.filter(
        (p) =>
          p.summary &&
          !isUpgrade(p) &&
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
  return { text: textOf(ownNamespace ? ["seaweedfs-operator"] : held), fallback, refused, mixed }
}

export const withLayer = (values: Values, release: Release, layer: unknown): Values => ({
  ...values,
  [release.component]: {
    ...values[release.component],
    releases: {
      ...values[release.component]?.releases,
      [release.release]: layer as Layer,
    },
  },
})

/** The layer of `onto` with the inputs that `draft` changes in `release`. An input is replayed
 * whole, including literal patches that already matched the base. */
export function withInputs(base: Fields, draft: Values, release: Release, onto: Release): Layer {
  let layer = onto.layer
  for (const input of base.forms[release.component]?.inputs ?? []) {
    if (!release.patches[input.name]) continue
    const { text, mixed } = fieldOf([release], draft, input)
    if (!mixed && text !== fieldOf([release], {}, input).text)
      layer = setInput(onto, layer, input, text)
  }
  return layer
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
