// The server answers each plan once: apply it, or ask (`Decision`). A form that says a reason on its
// own screen, such as "Anyone can open it", is the question, so nothing asks that again.
import type { Schemas } from "@/api/client"

type Reason = Schemas.AskReason

/** Whether the person must still see the plan: it asks for a reason that is not in `said`. */
export const asksMore = (
  { reasons }: Pick<Schemas.Decision, "reasons">,
  said: readonly Reason[] = [],
): boolean => reasons.some(({ reason }) => !said.includes(reason))

/** The reasons whose button is red: something is deleted, stops or is cut off. */
const cuts = new Set<Reason>([
  "deletes",
  "losesData",
  "deletesKeys",
  "stops",
  "removesDomain",
  "closesPort",
  "isolates",
])

export const cutsOff = ({ reasons }: Pick<Schemas.Decision, "reasons">): boolean =>
  reasons.some(({ reason }) => cuts.has(reason))
