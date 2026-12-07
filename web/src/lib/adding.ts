import type { Schemas } from "@/api/client"
import { store } from "@/lib/stores"
import { toYaml } from "@/lib/yaml-out"

export type AddWhat =
  | "image"
  | "git"
  | "upload"
  | "compose"
  | "template"
  | "objectStorage"
  | Schemas.DatabaseEngine

/** The "New" form open over any page, so the menu, the palette and the empty project share it. */
export const adding = store<{ project: string; what: AddWhat } | null>(null)

export const openAdd = (project: string, what: AddWhat) => adding.set({ project, what })

// A form's objects handed to the YAML page: kept in memory, not the URL or storage, as they may
// hold variable values.
let handoff: { project: string; yaml: string } | null = null

export function handOff(project: string, yaml: string) {
  handoff = { project, yaml }
}

/** The objects the `create` changes of a draft make, as YAML documents for the YAML page. */
export const createdYaml = (changes: readonly Schemas.Change[]) =>
  toYaml(changes.flatMap((c) => (c.op === "create" && c.object ? [c.object] : [])))

export function handedOff(project: string): string | null {
  return handoff?.project === project ? handoff.yaml : null
}

export function dropHandoff(project: string) {
  if (handoff?.project === project) handoff = null
}
