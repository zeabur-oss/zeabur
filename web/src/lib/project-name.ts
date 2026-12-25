// The project list's entry for one namespace, which carries its display name and icon: what the
// shell names a project by, without reading its project document.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { namespaceQuery, projectsQuery } from "@/api/queries"

export function useProjectSummary(name: string): Schemas.ProjectSummary | undefined {
  return useQuery({
    ...projectsQuery,
    select: (list) => list.items.find((p) => p.name === name),
  }).data
}

export type OutsideNamespace = Pick<Schemas.ProjectNamespace, "name" | "system">

/** The namespace when it is not a project. A person who may not list the namespaces may still open
 * one, so without a list the namespace itself says it. */
export function useOutside(name: string | undefined): OutsideNamespace | undefined {
  const listed = useProjectSummary(name ?? "")
  const { data } = useQuery({ ...namespaceQuery(name ?? ""), enabled: Boolean(name) && !listed })
  const namespace = listed ?? data
  return namespace && !namespace.adopted ? namespace : undefined
}
