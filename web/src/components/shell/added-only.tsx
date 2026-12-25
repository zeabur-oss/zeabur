import { Navigate } from "@tanstack/react-router"
import type { ReactNode } from "react"

import { useOutside } from "@/lib/project-name"
import type { Place } from "@/lib/place"

/** Leads from the pages that only a project has to the namespace's own page, which says how to add
 * it. */
export function AddedOnly({ place, children }: { place: Place; children: ReactNode }) {
  const { project, entry } = place
  const outside = useOutside(project)
  if (project && outside && (entry === "create" || entry === "settings"))
    return <Navigate to="/projects/$project" params={{ project }} replace />
  return children
}
