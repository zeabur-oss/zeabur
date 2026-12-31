// The apply of a project plan: the changes it was made from and its writes, sent back unchanged.
// It never throws: how it ended is its answer.
import { type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { unfinished, type Ending, type Unfinished } from "@/model/effects"

export async function applyPlan(
  project: string,
  changes: Schemas.Change[],
  plan: Pick<Schemas.PlanResponse, "objects">,
  via?: Schemas.Via,
  /** How an apply of the same plan ended, to send only the writes that are left. */
  before?: Unfinished,
): Promise<Ending> {
  const writes = plan.objects.map(({ target, write, fills, change }) => ({
    target,
    write,
    fills,
    change,
  }))
  try {
    const { applied } = await zeabur.applyProject(project, {
      changes,
      writes,
      done: before?.problem.applied,
      lost: before?.lost,
      via,
    })
    return { end: "done", applied }
  } catch (error) {
    return unfinished(error, before)
  }
}
