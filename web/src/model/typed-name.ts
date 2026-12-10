// The name a person types to confirm a plan that deletes something.
import type { Schemas } from "@/api/client"

type Change = Schemas.Change
type Planned = Pick<Schemas.PlanResponse, "objects"> & { preview?: Schemas.Preview }

/** The objects `plan` deletes and creates again, because Kubernetes does not make the change in
 * place. */
export function recreated(plan: Planned): Schemas.PlanTarget[] {
  return plan.objects.flatMap((o, i) =>
    o.write.type === "create" &&
    plan.objects
      .slice(0, i)
      .some(
        (e) =>
          e.write.type === "delete" &&
          e.target.kind === o.target.kind &&
          e.target.name === o.target.name,
      )
      ? [o.target]
      : [],
  )
}

/** The name a person types to confirm a plan that deletes something: the project's when it
 * deletes `project`, else the first object it deletes, else the first StatefulSet it creates
 * again whose claims go with it; `undefined` when there is none. */
export function typedName(
  changes: readonly Change[],
  project?: string,
  plan?: Planned,
): string | undefined {
  for (const change of changes) {
    if (
      (change.op === "deleteProject" || change.op === "forceDeleteProject") &&
      project !== undefined
    )
      return project
    if (change.op === "delete") return change.name
  }
  const losses = (plan?.preview?.dataLoss ?? []).filter((d) => d.kind === "claimsOfStatefulSet")
  return plan
    ? recreated(plan).find((target) =>
        losses.some((d) => d.workload?.kind === target.kind && d.workload.name === target.name),
      )?.name
    : undefined
}

/** Whether a plan still waits for its name to be typed: it deletes something, and `typed` is
 * not that name (surrounding spaces aside; case counts, as Kubernetes names are lower case). */
export function awaitsName(
  changes: readonly Change[],
  typed: string,
  project?: string,
  plan?: Planned,
): boolean {
  const name = typedName(changes, project, plan)
  return name !== undefined && typed.trim() !== name
}

const NAME_MARK = "\u0000"

/** The text before and after the name in the sentence `say` makes around one. */
export function aroundName(say: (name: string) => string): [string, string] {
  const [before = "", after = ""] = say(NAME_MARK).split(NAME_MARK)
  return [before, after]
}
