// What each namespace's pods use across the cluster (`GET /cluster/usage`), grouped as the
// cluster page shows it: projects, other namespaces, and those Kubernetes keeps for itself.
import type { Schemas } from "@/api/client"
import { memoryOf, millicoresOf } from "@/lib/amount"

export type ClusterUsage = Schemas.ClusterUsage
export type NamespaceUsage = Schemas.NamespaceUsage
export type Resource = "cpu" | "memory"

const amount = (list: Schemas.ResourceList, resource: Resource) =>
  (resource === "cpu" ? millicoresOf(list) : memoryOf(list)) ?? 0

/** What a row leads with: measured use when metrics-server answered, else what pods reserve. */
export function lead(item: NamespaceUsage, resource: Resource): number {
  return amount(item.usage ?? item.requests, resource)
}

export const reserved = (item: NamespaceUsage, resource: Resource) =>
  amount(item.requests, resource)

/** The most the namespace's pods may use together; unknown while any pod sets no limit. */
export function maximum(item: NamespaceUsage, resource: Resource): number | undefined {
  return item.pods > 0 && item.unlimited[resource] === 0 ? amount(item.limits, resource) : undefined
}

const byLead = (resource: Resource) => (a: NamespaceUsage, b: NamespaceUsage) =>
  lead(b, resource) - lead(a, resource) || a.namespace.localeCompare(b.namespace)

export interface Groups {
  projects: NamespaceUsage[]
  others: NamespaceUsage[]
  system: NamespaceUsage[]
}

/** Each group largest first. Without the namespaces' labels, nothing counts as a project. */
export function groups(items: readonly NamespaceUsage[], resource: Resource): Groups {
  const sorted = items.toSorted(byLead(resource))
  return {
    projects: sorted.filter((i) => !i.system && i.adopted === true),
    others: sorted.filter((i) => !i.system && i.adopted !== true),
    system: sorted.filter((i) => i.system),
  }
}

export const together = (items: readonly NamespaceUsage[], resource: Resource) =>
  items.reduce((sum, i) => sum + lead(i, resource), 0)

/** The whole cluster, and what is left of it once every group has its part. */
export interface Whole {
  /** What the shares are of; `undefined` when the nodes were not read. */
  size?: number
  /** The system and the components: the rest of what the nodes use, their own processes
   * included. */
  system: number
  /** `undefined` when the use of any node was not read. */
  free?: number
}

/** Memory in use is over the capacity, as on a server's card, and everything else over what is
 * allocatable. */
export function wholeOf(
  { projects, others, system }: Groups,
  resource: Resource,
  measured: boolean,
  nodes?: Pick<Schemas.NodeList, "items" | "totals">,
): Whole {
  const read = resource === "cpu" ? millicoresOf : memoryOf
  const pods = together(system, resource)
  if (!nodes) return { system: pods }
  const { items, totals } = nodes
  const size = read(measured && resource === "memory" ? totals.capacity : totals.allocatable)
  const taken = measured
    ? items.every((node) => node.usage)
      ? read(totals.usage)
      : undefined
    : read(totals.requests)
  if (!size) return { system: pods }
  if (taken === undefined) return { size, system: pods }
  const named = together(projects, resource) + together(others, resource)
  const rest = Math.max(taken - named, pods)
  return { size, system: rest, free: Math.max(size - named - rest, 0) }
}

export const shownName = (item: NamespaceUsage) => item.displayName ?? item.namespace
