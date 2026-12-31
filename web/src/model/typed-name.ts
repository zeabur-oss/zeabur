// The name a person types to confirm a plan that deletes something.
import type { Schemas } from "@/api/client"

type Change = Schemas.Change

/** Whether a deletion is of a policy that Connections from other projects writes (zeabur-model
 * `PROJECT_POLICY` and `allow_name`). */
const isReachPolicy = ({ resource, name }: Extract<Change, { op: "delete" }>) =>
  resource.resource === "networkpolicies" &&
  (name === "zeabur-project" || name.startsWith("zeabur-allow-from-"))

/** The name a person types to confirm a plan that deletes something: the project's when it
 * deletes `project`, else the first object it deletes; `undefined` when there is none. The rules
 * the project's settings write lose nothing: one choice there writes them again. */
export function typedName(changes: readonly Change[], project?: string): string | undefined {
  for (const change of changes) {
    if (
      (change.op === "deleteProject" || change.op === "forceDeleteProject") &&
      project !== undefined
    )
      return project
    if (change.op === "delete" && !isReachPolicy(change)) return change.name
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
