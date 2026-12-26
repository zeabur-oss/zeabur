// Who can use a server: every service, or only the ones ticked. The form is the drawer's first
// step; the second says what the change does before anything is written. Opening a server to every
// service does not wait for the list of services.
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedNames } from "@/components/folded"
import { StatusDot } from "@/components/status"
import { useMutation, useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { nodesQuery, refresh } from "@/api/queries"
import { applyReservation, reservationPlanQuery, reservationQuery } from "@/api/reservation"
import { PlanDiffs } from "@/components/cluster-plan"
import { LoadingRows } from "@/components/page"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import {
  isChanged,
  reservationForm,
  reservationRequest,
  workloadKey,
  workloadName,
  type ReservationForm,
} from "@/model/reservation"
import { Others, Services, WhoField, type Who } from "@/routes/cluster/server-reserve-fields"
import { Button } from "@zeabur-oss/design-system/components/button"

export function ReserveDrawer({
  node: { name, reserved: now },
  onClose,
}: {
  node: Schemas.NodeView
  onClose: () => void
}) {
  const t = useT()
  const [reserved] = useState(now)
  const [who, setWho] = useState<Who>(reserved ? "chosen" : "all")
  const [edited, setEdited] = useState<ReservationForm>()
  const [asked, setAsked] = useState<Schemas.ReservationRequest>()
  // The list must not move under the person while the drawer is open.
  const read = useQuery({ ...reservationQuery(name), refetchOnWindowFocus: false })
  const services = read.data?.services
  const form = edited ?? (services && reservationForm(reserved, services))
  const next = (): Schemas.ReservationRequest | undefined => {
    if (who === "all") return reserved ? { type: "all" } : undefined
    if (!services || !form || (reserved && !isChanged(services, form))) return undefined
    return reservationRequest(services, form)
  }
  if (asked)
    return (
      <Review node={name} request={asked} onBack={() => setAsked(undefined)} onClose={onClose} />
    )
  const request = next()
  const review = () => setAsked(request)
  return (
    <FormDrawer
      title={t("reserve.title", name)}
      onClose={onClose}
      footer={<ReviewFooter onCancel={onClose} onReview={review} disabled={!request} />}
    >
      <ReviewForm onReview={review}>
        <WhoField who={who} onChange={setWho} />
        {read.data ? <Others now={read.data} /> : null}
        {who === "chosen" ? (
          <>
            {reserved ? null : <p className="text-pretty">{t("reserve.stays")}</p>}
            <Chosen read={read} form={form} onChange={setEdited} />
          </>
        ) : null}
      </ReviewForm>
    </FormDrawer>
  )
}

/** The services that can start here from now on. */
function Chosen({
  read,
  form,
  onChange,
}: {
  read: UseQueryResult<Schemas.Reservation>
  form: ReservationForm | undefined
  onChange: (form: ReservationForm) => void
}) {
  const t = useT()
  if (read.data && form)
    return <Services services={read.data.services} form={form} onChange={onChange} />
  if (isUnread(read)) return <Problem error={read.error} />
  return <LoadingRows label={t("common.loading")} rows={4} />
}

function Review({
  node,
  request,
  onBack,
  onClose,
}: {
  node: string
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
  const ready = !plan.isFetching && plan.data !== undefined && plan.data.writes.length > 0
  return (
    <FormDrawer
      title={t("reserve.review", node)}
      onClose={onClose}
      footer={
        <div className="flex items-center justify-between gap-2">
          <Button variant="ghost" onClick={onBack}>
            {t("plan.back")}
          </Button>
          <Button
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
            describe={<Consequences node={node} request={request} plan={plan.data} />}
          />
        )}
        {apply.isError ? <Problem error={apply.error} /> : null}
      </div>
    </FormDrawer>
  )
}

/** What happens to the services, the worst first. One that can't start again has only that row. */
function Consequences({
  node,
  request,
  plan: { replaced, stranded, stillAllowed, system },
}: {
  node: string
  request: Schemas.ReservationRequest
  plan: Schemas.ReservationPlan
}) {
  const t = useT()
  if (request.type === "all") return <p className="text-pretty">{t("reserve.open", node)}</p>
  if (stranded && [replaced, stranded, stillAllowed, system].every((group) => group.length === 0))
    return <p className="text-pretty">{t("reserve.quiet", node)}</p>
  const chosen = new Set(request.services.map(workloadKey))
  const lost = new Set(stranded?.map(workloadKey))
  const back = replaced.filter((service) => !lost.has(workloadKey(service.workload)))
  const stopping = new Set(replaced.map((service) => workloadKey(service.workload)))
  const names = (services: Schemas.ReplacedService[]) => services.map((s) => s.workload)
  return (
    <Card>
      <Effect
        warn
        services={stranded?.filter((service) => stopping.has(workloadKey(service))) ?? []}
        title={(n) => t("reserve.stranded", n)}
        why={t("reserve.stranded.why", node)}
      />
      <Effect
        warn
        services={stranded?.filter((service) => !stopping.has(workloadKey(service))) ?? []}
        title={(n) => t("reserve.strandedLater", n)}
        why={t("reserve.strandedLater.why", node)}
      />
      {stranded ? null : (
        <ListRow
          as="div"
          leading={<StatusDot health="warn" />}
          title={t("reserve.disksUnread")}
          description={
            <p className="text-pretty text-secondary">{t("reserve.disksUnread.why", node)}</p>
          }
        />
      )}
      <Effect
        warn
        services={names(back.filter((service) => !chosen.has(workloadKey(service.workload))))}
        title={(n) => t("reserve.leftOut", n)}
        why={t("reserve.leftOut.why", node)}
      />
      <Effect
        warn
        services={system}
        title={() => t("reserve.system")}
        why={t("reserve.system.why", node)}
      />
      <Effect
        warn
        services={names(back.filter((service) => service.stops))}
        title={(n) => t("reserve.stops", n)}
        why={t("reserve.stops.why")}
      />
      <Effect
        services={names(back.filter((service) => !service.stops))}
        title={(n) => t("reserve.replaced", n)}
        why={t("reserve.replaced.why")}
      />
      <Effect
        services={stillAllowed}
        title={(n) => t("reserve.still", n)}
        why={t("reserve.still.why")}
      />
    </Card>
  )
}

function Effect({
  services,
  title,
  why,
  warn = false,
}: {
  services: Schemas.NodeWorkload[]
  title: (n: number) => string
  why: string
  warn?: boolean
}) {
  if (services.length === 0) return null
  return (
    <ListRow
      as="div"
      leading={<StatusDot health={warn ? "warn" : "idle"} />}
      title={title(services.length)}
      description={
        <div className="flex min-w-0 flex-col gap-0.5">
          <p className="text-pretty text-secondary">{why}</p>
          <FoldedNames names={services.map(workloadName)} />
        </div>
      }
    />
  )
}
