// An apply refused because the project moved on after the review (`changed`, before anything was
// written) plans the same change again and shows it; nothing more is written than was reviewed.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"

/** The plan the person reviewed before the apply was refused. */
export type Reviewed = Pick<Schemas.PlanResponse, "objects">

const key = ({ target }: Schemas.PlannedObject) =>
  `${target.apiVersion}/${target.kind}/${target.name}`

/** What the new plan adds, drops or writes under a reused name. */
export function changedSince(t: Translate, reviewed: Reviewed, plan: Reviewed) {
  const named = (object: Schemas.PlannedObject) =>
    `${kindName(t, object.target.kind)} ${object.target.name}`
  const before = new Map(reviewed.objects.map((o) => [key(o), o.uid]))
  const after = new Set(plan.objects.map(key))
  return {
    added: plan.objects.filter((o) => !before.has(key(o))).map(named),
    dropped: reviewed.objects.filter((o) => !after.has(key(o))).map(named),
    replaced: plan.objects
      .filter((o) => {
        const uid = before.get(key(o))
        return uid && o.uid && uid !== o.uid
      })
      .map(named),
  }
}
