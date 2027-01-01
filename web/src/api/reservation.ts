// Who can use a server, and its labels. A read lists the services of every project, so no timer
// repeats it.
import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { applySetting } from "@/api/queries/settings"
import { refresh, reviewOnce } from "@/api/query-client"
import * as zeabur from "@/api/zeabur"

export const reservationQuery = (node: string) =>
  queryOptions({
    queryKey: ["cluster", "reservation", node],
    queryFn: async ({ signal }) => await zeabur.getNodeReservation(node, { signal }),
  })

/** Writes nothing. */
export const reservationPlanQuery = (node: string, request: Schemas.ReservationRequest) =>
  queryOptions({
    queryKey: ["cluster", "reservation-plan", node, request],
    queryFn: async ({ signal }) => await zeabur.planNodeReservation(node, request, { signal }),
    ...reviewOnce,
  })

export async function applyReservation(node: string, plan: Schemas.ReservationPlan) {
  await applySetting({ type: "nodeReservation", node }, plan)
  void refresh(reservationQuery(node))
}

/** A change names its labels, so the form is what the person reviews. */
export async function changeLabels(node: string, change: Schemas.NodeLabelsRequest) {
  const plan = await zeabur.planNodeLabels(node, change)
  if (plan.writes.length > 0) await applySetting({ type: "nodeLabels", node }, plan)
}
