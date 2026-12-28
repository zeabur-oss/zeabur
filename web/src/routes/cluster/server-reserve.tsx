// Who can use a server: every service, only the ones ticked, or only builds. The form is the drawer's first
// step; the second says what the change does before anything is written. Opening a server to every
// service does not wait for the list of services.
import { useMutation, useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { refreshNodes } from "@/api/queries"
import { applyReservation, reservationPlanQuery, reservationQuery } from "@/api/reservation"
import { PlanDiffs } from "@/components/cluster-plan"
import { LoadingRows } from "@/components/page"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { Entry, FoldedNames, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import {
  buildsWait,
  nextReservation,
  reservationForm,
  whoNow,
  workloadKey,
  workloadName,
  type ReservationForm,
  type Who,
} from "@/model/reservation"
import {
  BuildsWaiting,
  ForBuilds,
  Others,
  Services,
  WhoField,
} from "@/routes/cluster/server-reserve-fields"
import { Button } from "@zeabur-oss/design-system/components/button"

export function ReserveDrawer({
  node,
  servers,
  onClose,
}: {
  node: Schemas.NodeView
  servers: Schemas.NodeView[]
  onClose: () => void
}) {
  const t = useT()
  const { name } = node
  const [now] = useState(whoNow(node))
  const reserved = now === "chosen"
  const [who, setWho] = useState<Who>(now)
  const [edited, setEdited] = useState<ReservationForm>()
  const [asked, setAsked] = useState<Schemas.ReservationRequest>()
  // The list must not move under the person while the drawer is open.
  const read = useQuery({ ...reservationQuery(name), refetchOnWindowFocus: false })
  const services = read.data?.services
  const builds = read.data?.builds
  const offered = now === "builds" || (Boolean(builds) && servers.length > 1)
  const form = edited ?? (services && reservationForm(reserved, services))
  if (asked)
    return (
      <Review
        node={name}
        forBuilds={now === "builds"}
        request={asked}
        onBack={() => setAsked(undefined)}
        onClose={onClose}
      />
    )
  const request = nextReservation({ who, now, waiting: buildsWait(builds), services, form })
  const review = () => setAsked(request)
  return (
    <FormDrawer
      title={t("reserve.title", name)}
      onClose={onClose}
      footer={<ReviewFooter onCancel={onClose} onReview={review} disabled={!request} />}
    >
      <ReviewForm onReview={review}>
        <WhoField who={who} builds={offered} onChange={setWho} />
        <BuildsWaiting builds={builds} offered={offered} />
        {who === "builds" ? <ForBuilds node={node} servers={servers} services={services} /> : null}
        {read.data ? <Others now={read.data} /> : null}
        {who === "chosen" ? (
          <Chosen read={read} reserved={reserved} form={form} onChange={setEdited} />
        ) : null}
      </ReviewForm>
    </FormDrawer>
  )
}

/** The services that can start here from now on. */
function Chosen({
  read,
  reserved,
  form,
  onChange,
}: {
  read: UseQueryResult<Schemas.Reservation>
  /** The server is kept for chosen services now. */
  reserved: boolean
  form: ReservationForm | undefined
  onChange: (form: ReservationForm) => void
}) {
  const t = useT()
  return (
    <>
      {reserved ? null : <p className="text-pretty">{t("reserve.stays")}</p>}
      <ChosenServices read={read} form={form} onChange={onChange} />
    </>
  )
}

function ChosenServices({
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
  forBuilds,
  request,
  onBack,
  onClose,
}: {
  node: string
  /** The server is kept for builds now. */
  forBuilds: boolean
  request: Schemas.ReservationRequest
  onBack: () => void
  onClose: () => void
}) {
  const t = useT()
  const plan = useQuery(reservationPlanQuery(node, request))
  const apply = useMutation({
    mutationFn: (planned: Schemas.ReservationPlan) => applyReservation(node, planned),
    onSuccess: onClose,
    onSettled: () => void refreshNodes(),
  })
  const ready = !plan.isFetching && plan.data !== undefined && plan.data.writes.length > 0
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
              <Consequences node={node} forBuilds={forBuilds} request={request} plan={plan.data} />
            }
          />
        )}
        {apply.isError ? <Problem error={apply.error} /> : null}
      </div>
    </FormDrawer>
  )
}

/** What builds do after the change, when they go to other servers. */
function BuildsMoved({
  node,
  request,
  plan,
}: {
  node: string
  request: Schemas.ReservationRequest
  plan: Schemas.ReservationPlan
}) {
  const t = useT()
  if (!plan.buildsMove) return null
  const title =
    request.type === "builds" ? t("reserve.builds.move", node) : t("reserve.builds.anywhere")
  return (
    <Entry health="idle" title={title}>
      <p className="text-pretty text-secondary">{t("reserve.builds.cache")}</p>
    </Entry>
  )
}

/** A change that no service notices. */
function Unnoticed({
  node,
  forBuilds,
  request,
  plan,
}: {
  node: string
  forBuilds: boolean
  request: Schemas.ReservationRequest
  plan: Schemas.ReservationPlan
}) {
  const t = useT()
  const said = {
    all: forBuilds ? "reserve.builds.open" : "reserve.open",
    chosen: "reserve.quiet",
    builds: "reserve.builds.quiet",
  } as const
  return (
    <div className="flex flex-col gap-4">
      {plan.writes.some((write) => write.target.kind === "Node") ? (
        <p className="text-pretty">{t(said[request.type], node)}</p>
      ) : null}
      {plan.buildsMove ? (
        <Sheet>
          <BuildsMoved node={node} request={request} plan={plan} />
        </Sheet>
      ) : null}
    </div>
  )
}

const keptOut = {
  chosen: { stranded: "reserve.strandedLater.why", disksUnread: "reserve.disksUnread.why" },
  builds: { stranded: "reserve.builds.stranded", disksUnread: "reserve.builds.disksUnread" },
} as const

/** What happens to the services, the worst first. One that can't start again has only that row. */
function Consequences({
  node,
  forBuilds,
  request,
  plan,
}: {
  node: string
  /** The server is kept for builds now. */
  forBuilds: boolean
  request: Schemas.ReservationRequest
  plan: Schemas.ReservationPlan
}) {
  const t = useT()
  const { replaced, stranded, stillAllowed, system } = plan
  if (
    request.type === "all" ||
    [replaced, stranded, stillAllowed, system].every((group) => group?.length === 0)
  )
    return <Unnoticed node={node} forBuilds={forBuilds} request={request} plan={plan} />
  const why = keptOut[request.type]
  const chosen = new Set(request.type === "chosen" ? request.services.map(workloadKey) : [])
  const lost = new Set(stranded?.map(workloadKey))
  const back = replaced.filter((service) => !lost.has(workloadKey(service.workload)))
  const stopping = new Set(replaced.map((service) => workloadKey(service.workload)))
  const names = (services: Schemas.ReplacedService[]) => services.map((s) => s.workload)
  return (
    <Sheet>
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
        why={t(why.stranded, node)}
      />
      {stranded ? null : (
        <Entry health="warn" title={t("reserve.disksUnread")}>
          <p className="text-pretty text-secondary">{t(why.disksUnread, node)}</p>
        </Entry>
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
      <BuildsMoved node={node} request={request} plan={plan} />
    </Sheet>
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
    <Entry health={warn ? "warn" : "idle"} title={title(services.length)}>
      <p className="text-pretty text-secondary">{why}</p>
      <FoldedNames names={services.map(workloadName)} />
    </Entry>
  )
}
