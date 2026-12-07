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

/** The namespace that uses the most, when any uses something. */
export function largest(
  items: readonly NamespaceUsage[],
  resource: Resource,
): NamespaceUsage | undefined {
  const first = items.toSorted(byLead(resource))[0]
  return first && lead(first, resource) > 0 ? first : undefined
}

export const shownName = (item: NamespaceUsage) => item.displayName ?? item.namespace
