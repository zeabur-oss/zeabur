// What the shell names the open project by: its Namespace carries the display name, the icon and
// whether it is being deleted. The project list has them too, but reads every project.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { namespaceQuery } from "@/api/queries/projects"

export function useProjectSummary(name: string): Schemas.ProjectNamespace | undefined {
  return useQuery(namespaceQuery(name)).data
}

export type OutsideNamespace = Pick<Schemas.ProjectNamespace, "name" | "system">

/** The namespace when it is not a project. */
export function useOutside(name: string | undefined): OutsideNamespace | undefined {
  const { data } = useQuery({ ...namespaceQuery(name ?? ""), enabled: Boolean(name) })
  return data && !data.adopted ? data : undefined
}
