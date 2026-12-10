// The name a person types to confirm a plan that deletes something.
import type { Schemas } from "@/api/client"

type Change = Schemas.Change

/** The object a change deletes, by name: a `delete`, or a form the server opens into one. */
function deletedName(change: Change): string | undefined {
  switch (change.op) {
    case "delete":
      return change.name
    case "disallowNamespace":
      return change.policy
    case "stopVolumeBackups":
      return `${change.claim}-backup`
    case "removeDatabaseBackup":
      return change.backup
    case "deleteBucket":
      return change.name
    default:
      return undefined
  }
}

/** The name a person types to confirm a plan that deletes something: the project's when it
 * deletes `project`, else the first object it deletes; `undefined` when there is none. */
export function typedName(changes: readonly Change[], project?: string): string | undefined {
  for (const change of changes) {
    if (
      (change.op === "deleteProject" || change.op === "forceDeleteProject") &&
      project !== undefined
    )
      return project
    const name = deletedName(change)
    if (name !== undefined) return name
  }
  return undefined
}

/** Whether a plan still waits for its name to be typed: it deletes something, and `typed` is
 * not that name (surrounding spaces aside; case counts, as Kubernetes names are lower case). */
export function awaitsName(changes: readonly Change[], typed: string, project?: string): boolean {
  const name = typedName(changes, project)
  return name !== undefined && typed.trim() !== name
}

const NAME_MARK = "\u0000"

/** The text before and after the name in the sentence `say` makes around one. */
export function aroundName(say: (name: string) => string): [string, string] {
  const [before = "", after = ""] = say(NAME_MARK).split(NAME_MARK)
  return [before, after]
}
