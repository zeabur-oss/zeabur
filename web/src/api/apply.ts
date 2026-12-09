// The apply of a project plan: the changes it was made from and its writes, sent back unchanged.
import { type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"

export async function applyPlan(
  project: string,
  changes: Schemas.Change[],
  plan: Pick<Schemas.PlanResponse, "objects">,
  via?: Schemas.Via,
) {
  const writes = plan.objects.map(({ target, write, fills, change }) => ({
    target,
    write,
    fills,
    change,
  }))
  return await zeabur.applyProject(project, { changes, writes, via })
}
