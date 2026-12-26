import type { Schemas } from "@/api/client"

type Kind = Schemas.ObjectKind

/** As `unreadable` names a kind. */
const resourceKey = (kind: Pick<Kind, "group" | "resource">) =>
  kind.group ? `${kind.resource}.${kind.group}` : kind.resource

/** As the API names a kind. */
export const kindKey = (kind: Pick<Kind, "group" | "resource">) =>
  `${kind.group || "core"}/${kind.resource}`

export function visibleKinds(
  kinds: readonly Kind[],
  pins: readonly string[],
  refusedBy: ReadonlyMap<string, Schemas.Status>,
  { generated, empty }: { generated: boolean; empty: boolean },
) {
  const isPinned = (k: Kind) => pins.includes(kindKey(k))
  const order = (k: Kind) => (isPinned(k) ? 0 : k.listed || refusedBy.has(resourceKey(k)) ? 1 : 2)
  return kinds
    .filter((k) => isPinned(k) || generated || !k.generated)
    .filter((k) => isPinned(k) || empty || !(k.listed && k.items.length === 0))
    .toSorted((a, b) => order(a) - order(b) || a.kind.localeCompare(b.kind))
}

function matchingObjects(kind: Kind, needle: string, nameOf: (kind: string) => string) {
  const kindMatches =
    !needle || `${kind.kind} ${nameOf(kind.kind)} ${kind.group}`.toLowerCase().includes(needle)
  const matching = kind.items.filter((o) => kindMatches || o.name.toLowerCase().includes(needle))
  if (!kindMatches && matching.length === 0) return undefined
  return matching
}

export type ObjectRow =
  | {
      type: "kind"
      kind: Kind
      key: string
      count?: number
      loading: boolean
      refused: boolean
    }
  | { type: "object"; kind: Kind; object: Schemas.ObjectSummary }
  | { type: "refused"; kind: Kind; refused: Schemas.Status }

export function objectRows(
  shown: readonly Kind[],
  needle: string,
  nameOf: (kind: string) => string,
  loading: ReadonlySet<string>,
  refusedBy: ReadonlyMap<string, Schemas.Status>,
) {
  const rows: ObjectRow[] = []
  for (const kind of shown) {
    const key = kindKey(kind)
    const matching = matchingObjects(kind, needle, nameOf)
    if (!matching) continue
    const refused = refusedBy.get(resourceKey(kind))
    rows.push({
      type: "kind",
      kind,
      key,
      count: kind.listed ? matching.length : undefined,
      loading: loading.has(key),
      refused: refused !== undefined,
    })
    if (refused) rows.push({ type: "refused", kind, refused })
    for (const object of matching) rows.push({ type: "object", kind, object })
  }
  return rows
}
