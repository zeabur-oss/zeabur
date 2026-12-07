import type { Schemas } from "@/api/client"

export interface Skipped {
  name: string
  tool: Schemas.Tool
}

export type ToolNote =
  | { kind: "skipped"; tool: Schemas.Tool; names: string[] }
  | { kind: "putBack"; tool: Schemas.Reapplier; object: string; paths: string[] }

/** What another tool does about a plan: the services it left out, the fields it will put back. */
export function toolNotes(
  plan: Pick<Schemas.PlanResponse, "objects">,
  skipped: Skipped[] = [],
): ToolNote[] {
  const notes: ToolNote[] = []
  const byTool = new Map<Schemas.Tool, string[]>()
  for (const s of skipped) byTool.set(s.tool, [...(byTool.get(s.tool) ?? []), s.name])
  for (const [tool, names] of byTool) notes.push({ kind: "skipped", tool, names })
  for (const object of plan.objects) {
    const paths = new Map<Schemas.Reapplier, string[]>()
    for (const owner of object.owners) {
      for (const tool of owner.reappliers) paths.set(tool, [...(paths.get(tool) ?? []), owner.path])
    }
    for (const [tool, owned] of paths)
      notes.push({ kind: "putBack", tool, object: object.target.name, paths: owned })
  }
  return notes
}
