import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { PodsOf } from "@/model/undo"
import { buildOps } from "@/components/plan/ops/build"
import { databaseOps } from "@/components/plan/ops/databases"
import { formOps } from "@/components/plan/ops/forms"
import { networkOps } from "@/components/plan/ops/network"
import { objectOps } from "@/components/plan/ops/objects"
import type { Change, Op, OpsOf, SentencePlan } from "@/components/plan/ops/op"
import { projectOps } from "@/components/plan/ops/project"
import { storageOps } from "@/components/plan/ops/storage"
import { taskOps } from "@/components/plan/ops/tasks"
import { workloadOps } from "@/components/plan/ops/workload"

export { rolling } from "@/components/plan/ops/workload"

/** The sentence and the button of every kind of change. A new one in the API fails to compile
 * until a group answers for it. */
const ops: OpsOf<Op> = {
  ...workloadOps,
  ...storageOps,
  ...objectOps,
  ...networkOps,
  ...buildOps,
  ...taskOps,
  ...projectOps,
  ...formOps,
  ...databaseOps,
}

export function sentenceOf<O extends Op>(
  t: Translate,
  change: Extract<Change, { op: O }>,
  podsOf: PodsOf,
  plan?: SentencePlan,
): string {
  return ops[change.op].sentence(t, change, podsOf, plan)
}

export function actionOfChange<O extends Op>(
  t: Translate,
  change: Extract<Change, { op: O }>,
  changes: readonly Change[],
  risk?: Schemas.Risk,
): string {
  return ops[change.op].action(t, change, changes, risk)
}
