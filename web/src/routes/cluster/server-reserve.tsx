// Who can use a server: every service, or only the ones ticked. The form is the drawer's first
// step; the second says what the change does before anything is written.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { nodesQuery, refresh } from "@/api/queries"
import { applyReservation, reservationPlanQuery, reservationQuery } from "@/api/reservation"
import { PlanDiffs } from "@/components/cluster-plan"
import { LoadingRows } from "@/components/page"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { Entry, FoldedNames, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import {
  isChanged,
  reservationForm,
  reservationRequest,
  workloadName,
  type ReservationForm,
} from "@/model/reservation"
import { ConfirmEffects } from "@/routes/cluster/confirm-effects"
import { ReserveFields } from "@/routes/cluster/server-reserve-fields"
import { Button } from "@zeabur-oss/design-system/components/button"

export function ReserveDrawer({ node, onClose }: { node: string; onClose: () => void }) {
  const t = useT()
  const read = useQuery(reservationQuery(node))
  if (read.data) return <Reserve node={node} data={read.data} onClose={onClose} />
  return (
    <FormDrawer
      title={t("reserve.title", node)}
      onClose={onClose}
      footer={<ReviewFooter onCancel={onClose} onReview={() => undefined} disabled />}
    >
      {isUnread(read) ? (
        <Problem error={read.error} />
      ) : (
        <LoadingRows label={t("common.loading")} rows={4} />
      )}
    </FormDrawer>
  )
}

function Reserve({
  node,
  data,
  onClose,
}: {
  node: string
  data: Schemas.Reservation
  onClose: () => void
}) {
  const t = useT()
  // What the form was opened with: a read in the background must not change it under the person.
  const [now] = useState(data)
  const [form, setForm] = useState<ReservationForm>(() => reservationForm(now))
  const [asked, setAsked] = useState<Schemas.ReservationRequest>()
  const review = () => setAsked(reservationRequest(now.services, form))
  if (asked)
    return (
      <Review
        node={node}
        limited={now.limited}
        request={asked}
        onBack={() => setAsked(undefined)}
        onClose={onClose}
      />
    )
  return (
    <FormDrawer
      title={t("reserve.title", node)}
      onClose={onClose}
      footer={
        <ReviewFooter onCancel={onClose} onReview={review} disabled={!isChanged(now, form)} />
      }
    >
      <ReviewForm onReview={review}>
        <ReserveFields now={now} form={form} onChange={setForm} />
      </ReviewForm>
    </FormDrawer>
  )
}

/** A plan with services that cannot start elsewhere is applied only once that is confirmed. */
export const canApply = (
  { writes, stuck }: Pick<Schemas.ReservationPlan, "writes" | "stuck">,
  confirmed: boolean,
) => writes.length > 0 && (confirmed || stuck.length === 0)

function Review({
  node,
  limited,
  request,
  onBack,
  onClose,
}: {
  node: string
  limited: boolean
  request: Schemas.ReservationRequest
  onBack: () => void
  onClose: () => void
}) {
  const t = useT()
  const plan = useQuery(reservationPlanQuery(node, request))
  const apply = useMutation({
    mutationFn: (planned: Schemas.ReservationPlan) => applyReservation(node, planned),
    onSuccess: onClose,
    onSettled: () => void refresh(nodesQuery),
  })
  const [confirmed, setConfirmed] = useState(false)
  const ready = !plan.isFetching && plan.data !== undefined && canApply(plan.data, confirmed)
  return (
    <FormDrawer
      title={t("reserve.review", node)}
      onClose={onClose}
      footer={
        <div className="flex items-center justify-between gap-2">
          <Button variant="ghost" size="sm" onClick={onBack}>
            {t("plan.back")}
          </Button>
          <Button
            size="sm"
            disabled={!ready}
            loading={apply.isPending}
            onClick={() => plan.data && apply.mutate(plan.data)}
          >
            {t("plan.apply")}
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        {plan.isPending || plan.isFetching ? (
          <LoadingRows label={t("plan.planning")} rows={3} />
        ) : plan.isError ? (
          <Problem error={plan.error} />
        ) : plan.data.writes.length === 0 ? (
          <p>{t("clusterBackups.plan.nothing")}</p>
        ) : (
          <PlanDiffs
            writes={plan.data.writes}
            describe={
              <>
                <Consequences node={node} limited={limited} request={request} plan={plan.data} />
                <ConfirmStuck plan={plan.data} confirmed={confirmed} onConfirm={setConfirmed} />
              </>
            }
          />
        )}
        {apply.isError ? <Problem error={apply.error} /> : null}
      </div>
    </FormDrawer>
  )
}

function ConfirmStuck({
  plan,
  confirmed,
  onConfirm,
}: {
  plan: Schemas.ReservationPlan
  confirmed: boolean
  onConfirm: (confirmed: boolean) => void
}) {
  const t = useT()
  if (plan.stuck.length === 0) return null
  return (
    <ConfirmEffects
      id="confirm-reserve"
      text={t("reserve.stuck.confirm")}
      confirmed={confirmed}
      onConfirm={onConfirm}
    />
  )
}

/** Each service once: under a stop when it stops, else under what happens to its replicas. */
function Consequences({
  node,
  limited,
  request,
  plan: { replaced, leaving, lost, stillAllowed, staying, stuck, system, zeabur },
}: {
  node: string
  limited: boolean
  request: Schemas.ReservationRequest
  plan: Schemas.ReservationPlan
}) {
  const t = useT()
  if (request.type === "all")
    return (
      <p className="text-pretty">{t(limited ? "reserve.open.limited" : "reserve.open", node)}</p>
    )
  const stops = [...replaced, ...leaving].filter((effect) => effect.stops)
  const names = (effects: Schemas.ReservationEffect[]) => effects.map((e) => e.workload)
  const steady = (effects: Schemas.ReservationEffect[]) => names(effects.filter((e) => !e.stops))
  const affected = [replaced, leaving, lost, stillAllowed, staying, stuck, system]
  if (affected.every((group) => group.length === 0))
    return <p className="text-pretty">{t("reserve.quiet", node)}</p>
  return (
    <Sheet>
      <Effect
        warn
        every
        services={lost}
        title={(n) => t("reserve.lost", n)}
        why={t("reserve.lost.why")}
      />
      <Effect
        warn
        every
        services={names(stuck.filter((e) => e.stops))}
        title={(n) => t("reserve.stuck", n)}
        why={t("reserve.stuck.now", node)}
      />
      <Effect
        warn
        every
        services={steady(stuck)}
        title={(n) => t("reserve.stuck", n)}
        why={t("reserve.stuck.later", node)}
      />
      <Effect
        warn
        services={system}
        title={() => t("reserve.system")}
        why={
          <>
            {t(request.now ? "reserve.system.now" : "reserve.system.later", node)}
            {zeabur
              ? ` ${t(request.now ? "reserve.system.zeabur" : "reserve.system.zeaburLater")}`
              : null}
          </>
        }
      />
      <Effect
        warn
        services={names(stops)}
        title={(n) => t("reserve.stops", n)}
        why={t("reserve.stops.why")}
      />
      <Effect
        services={steady(replaced)}
        title={(n) => t("reserve.replaced", n)}
        why={t("reserve.replaced.why")}
      />
      <Effect
        services={steady(leaving)}
        title={(n) => t("reserve.leaving", n)}
        why={t("reserve.leaving.why")}
      />
      <Effect
        services={stillAllowed}
        title={(n) => t("reserve.still", n)}
        why={t("reserve.still.why")}
      />
      <Effect
        services={staying}
        title={(n) => t("reserve.staying", n)}
        why={t("reserve.staying.why")}
      />
    </Sheet>
  )
}

function Effect({
  services,
  title,
  why,
  warn = false,
  every = false,
}: {
  services: Schemas.NodeWorkload[]
  title: (n: number) => string
  why: ReactNode
  warn?: boolean
  /** Shows every name, for what does not come back. */
  every?: boolean
}) {
  const t = useT()
  if (services.length === 0) return null
  return (
    <Entry health={warn ? "warn" : "idle"} title={title(services.length)}>
      <p className="text-pretty text-secondary">{why}</p>
      {every ? (
        <p className="type-meta wrap-anywhere text-secondary" translate="no">
          {t("common.list", services.map(workloadName))}
        </p>
      ) : (
        <FoldedNames names={services.map(workloadName)} />
      )}
    </Entry>
  )
}
