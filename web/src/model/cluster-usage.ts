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
  /** `undefined` when what is taken was not read in full. */
  free?: number
}

/** The nodes, as far as the shares need them. */
interface Nodes extends Pick<Schemas.NodeList, "totals" | "podScan"> {
  items: readonly Pick<Schemas.NodeView, "usage">[]
}

/** What the nodes have in use or reserved; `undefined` when a node or some pods were not read. */
function takenOn(nodes: Nodes, measured: boolean): Schemas.ResourceList | null | undefined {
  const complete = measured ? nodes.items.every((node) => node.usage) : nodes.podScan === "complete"
  if (!complete) return undefined
  return measured ? nodes.totals.usage : nodes.totals.requests
}

/** Memory in use is over the capacity, as on a server's card, and everything else over what is
 * allocatable. */
export function wholeOf(
  { projects, others, system }: Groups,
  resource: Resource,
  measured: boolean,
  nodes?: Nodes,
): Whole {
  const read = resource === "cpu" ? millicoresOf : memoryOf
  const pods = together(system, resource)
  if (!nodes) return { system: pods }
  const { totals } = nodes
  const size = read(measured && resource === "memory" ? totals.capacity : totals.allocatable)
  const taken = read(takenOn(nodes, measured))
  if (!size) return { system: pods }
  if (taken === undefined) return { size, system: pods }
  const named = together(projects, resource) + together(others, resource)
  // Pods that wait for a node ask for room they have not taken yet, so the parts can exceed `taken`.
  return { size, system: Math.max(taken - named, pods), free: Math.max(size - taken, 0) }
}

export const shownName = (item: NamespaceUsage) => item.displayName ?? item.namespace
