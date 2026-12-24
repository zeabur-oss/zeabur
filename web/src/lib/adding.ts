import type { Schemas } from "@/api/client"
import { toYaml } from "@/lib/yaml-out"

export type AddWhat =
  | "image"
  | "git"
  | "upload"
  | "compose"
  | "objectStorage"
  | Schemas.DatabaseEngine

// The image or address a form begins with, and a form's objects handed to the YAML page: kept in
// memory, not the URL or storage, as they may hold a token or variable values.
let started: { project: string; what: AddWhat; start: string } | null = null
let handoff: { project: string; yaml: string } | null = null

export function startWith(project: string, what: AddWhat, start = "") {
  started = { project, what, start }
}

/** What the form of `what` begins with; empty when nothing was pasted for it. */
export const startOf = (project: string, what: AddWhat) =>
  started?.project === project && started.what === what ? started.start : ""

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
