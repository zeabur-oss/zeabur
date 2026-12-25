import type { Schemas } from "@/api/client"

export type ProjectAccess = Schemas.ProjectAccess

/** From this many projects on, the list has a filter. */
const FILTER_FROM = 11

/** The projects a person can use: those whose access could not be read first, then by role and
 * name. */
export function accessRows(projects: readonly ProjectAccess[]): ProjectAccess[] {
  const order = { admin: 1, developer: 2, viewer: 3, none: 4 }
  const rank = (p: ProjectAccess) => (p.role ? order[p.role] : 0)
  return projects
    .filter((p) => p.role !== "none")
    .toSorted((a, b) => rank(a) - rank(b) || projectName(a).localeCompare(projectName(b)))
}

export const accessHasFilter = (count: number) => count >= FILTER_FROM

/** Projects whose name or shown name holds every word of `query`. */
export function filterAccess(projects: readonly ProjectAccess[], query: string): ProjectAccess[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  if (words.length === 0) return [...projects]
  return projects.filter((p) => {
    const text = `${p.name} ${p.displayName ?? ""}`.toLowerCase()
    return words.every((word) => text.includes(word))
  })
}

export function projectName(project: Pick<ProjectAccess, "name" | "displayName">): string {
  return project.displayName?.trim() || project.name
}
