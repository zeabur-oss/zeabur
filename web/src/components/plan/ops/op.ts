import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { Messages } from "@/i18n/en"
import type { PodsOf } from "@/model/undo"

export type Change = Schemas.Change
export type Op = Change["op"]
export type ChangeOf<O extends Op> = Extract<Change, { op: O }>
export type PlainKey = {
  [K in keyof Messages]: Messages[K] extends string ? K : never
}[keyof Messages]

/** What the plan says about the objects a sentence reads. */
export type SentencePlan = Pick<Schemas.PlanResponse, "objects"> & { preview?: Schemas.Preview }

/** What one kind of change says to the person: its sentence and its confirm button. `changes` is
 * everything asked, for a button that counts. */
export interface OpInfo<O extends Op> {
  sentence: (t: Translate, change: ChangeOf<O>, podsOf: PodsOf, plan?: SentencePlan) => string
  action: (
    t: Translate,
    change: ChangeOf<O>,
    changes: readonly Change[],
    risk?: Schemas.Risk,
  ) => string
}

export type OpsOf<Ops extends Op> = { [O in Ops]: OpInfo<O> }

/** A change whose sentence and button do not depend on its fields. */
export const fixed = <O extends Op>(sentence: PlainKey, action: PlainKey): OpInfo<O> => ({
  sentence: (t) => t(sentence),
  action: (t) => t(action),
})
