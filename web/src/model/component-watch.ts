// What a chart's controller watches, read from and written to the person's layer at the JSON
// Pointers the plan names (RFC 6901).
import type { Schemas } from "@/api/client"

type Layer = Record<string, unknown>

const tokens = (pointer: string) =>
  pointer
    .split("/")
    .slice(1)
    .map((t) => t.replaceAll("~1", "/").replaceAll("~0", "~"))

const isMap = (value: unknown): value is Layer =>
  typeof value === "object" && value !== null && !Array.isArray(value)

const at = (layer: Layer, pointer: string): unknown =>
  tokens(pointer).reduce<unknown>((node, key) => (isMap(node) ? node[key] : undefined), layer)

/** `layer` with `value` at `pointer`, making the maps on the way. */
const set = (layer: Layer, pointer: string, value: unknown): Layer => {
  const [key, ...rest] = tokens(pointer)
  if (key === undefined) return layer
  if (rest.length === 0) return { ...layer, [key]: value }
  const child = isMap(layer[key]) ? layer[key] : {}
  return { ...layer, [key]: set(child, `/${rest.join("/")}`, value) }
}

/** The choice in `layer`: every namespace, or the listed ones. */
export function watchOf(layer: Layer, watch: Schemas.ReleaseWatch) {
  const listed = at(layer, watch.namespacesAt)
  const names = Array.isArray(listed)
    ? listed.filter((n): n is string => typeof n === "string")
    : watch.namespaces
  const chosen = watch.allAt ? at(layer, watch.allAt) : undefined
  return { all: typeof chosen === "boolean" ? chosen : watch.all, names }
}

/** `layer` watching every namespace, which lists none, or the namespaces `names`. */
export function withWatch(
  layer: Layer,
  watch: Schemas.ReleaseWatch,
  all: boolean,
  names: string[],
): Layer {
  const listed = set(layer, watch.namespacesAt, all ? [] : [...new Set(names)].sort())
  return watch.allAt ? set(listed, watch.allAt, all) : listed
}

/** The namespaces to offer: the projects, then the other namespaces the list or the plan names. */
export function choicesOf(watch: Schemas.ReleaseWatch, names: string[]) {
  const others = [...new Set([...names, ...watch.needed])]
    .filter((n) => !watch.projects.includes(n))
    .sort()
  return { projects: watch.projects, others }
}
