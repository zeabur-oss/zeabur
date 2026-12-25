import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowRightIcon from "~icons/ph/arrow-right"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { projectAlertsQuery, projectQuery, releasesQuery } from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { Ago, CopyButton } from "@/components/bits"
import {
  FactValue,
  LineButton,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
} from "@/components/overview-card"
import { ServiceIcon } from "@/components/service-icon"
import { SignInFacts } from "@/components/sign-in"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectKey, parseObjectKey } from "@/lib/objects"
import { serviceLink } from "@/lib/place"
import { alertsFor, folded } from "@/model/alerts"
import { isDomainEdge, neighboursOf, otherEnd, type Edge } from "@/model/connections"
import { edgeText } from "@/model/evidence"
import { wentBack } from "@/model/recent"
import { hasUsage, templateAmounts } from "@/model/usage"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import {
  imageParts,
  isTask,
  needsAttention,
  routesOf,
  statusOf,
  type Event,
  type Network,
  type Service,
} from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { Domains } from "@/routes/service/addresses"
import { Group } from "@/routes/service/group"
import { ScalingFact } from "@/routes/service/event-scaling"
import { LogTail } from "@/routes/service/log-tail"
import { useRecentHistory } from "@/routes/service/recent-history"
import { useReleaseWords } from "@/routes/service/release-words"
import { ServiceHistory, UsageFacts } from "@/routes/service/service-history"
import { useStanding } from "@/routes/service/standing"
import { StatusCard } from "@/routes/service/status-card"
import { RecentRuns, TaskFacts } from "@/routes/service/task-runs"
import { VulnerabilityFact } from "@/routes/service/vulnerabilities"

type OnTab = (place: ServicePlace, pod?: string) => void

/** How the service stands and is reached, what happened to it lately, and what it works with. */
export function OverviewTab({
  project,
  service,
  services,
  network,
  edges,
  events,
  onTab,
}: {
  project: string
  service: Service
  services: Service[]
  network: Network
  edges: Edge[]
  events: Event[]
  onTab: OnTab
}) {
  const runsOn = hasUsage(service)
  const { rollout, trace, said, problems, ofDomains, unreached } = useStanding(
    project,
    service,
    events,
  )
  const task = isTask(service.kind)
  const recent = useRecentHistory(
    project,
    runsOn ? service : undefined,
    needsAttention(statusOf(service)),
  )
  const drawn = ["installed", "empty", "loading"].includes(recent.state)
  return (
    <div className="@container flex flex-col gap-5">
      <OverviewCard>
        <StatusCard
          project={project}
          service={service}
          said={said}
          rollout={rollout}
          routes={trace.data?.routes ?? []}
          problems={problems}
          domainTrouble={ofDomains.size + unreached.size > 0}
          onTab={onTab}
        />
        <OverviewFacts>
          {task ? null : (
            <Domains
              trace={trace}
              expected={routesOf(network, service).length > 0}
              service={service.name}
              waiting={said.waiting}
              problems={ofDomains}
              onTab={onTab}
            />
          )}
          {service.schedule ? <TaskFacts project={project} service={service} /> : null}
          <LastDeployment project={project} service={service} onTab={onTab} />
          {runsOn && !drawn ? (
            <UsageFacts
              project={project}
              pods={service.pods}
              limits={templateAmounts(service).limits}
              onOpen={() => onTab("usage")}
            />
          ) : null}
          <ScalingFact project={project} service={service} />
          <SignInFacts project={project} service={service} />
          <VulnerabilityFact project={project} service={service} />
          <CreatedBy project={project} service={service} />
        </OverviewFacts>
      </OverviewCard>
      <LogTail project={project} service={service} />
      {runsOn ? (
        <ServiceHistory project={project} service={service} recent={recent} onTab={onTab} />
      ) : null}
      {service.kind === "CronJob" ? (
        <RecentRuns project={project} service={service} onAll={() => onTab("deployments")} />
      ) : null}
      <Alerts project={project} service={service} />
      <Related project={project} service={service} services={services} edges={edges} />
    </div>
  )
}

/** What the last deployment changed. A Job has none, and its image is nowhere else. */
function LastDeployment({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: OnTab
}) {
  const t = useT()
  const releases = useQuery({
    ...releasesQuery(project, service.kind, service.name),
    enabled: !isTask(service.kind),
  })
  if (service.kind === "Job") return <JobImage image={service.image} />
  const items = releases.data?.items ?? []
  const current = items.find((r) => r.current) ?? items[0]
  if (!current && !releases.isError) return null
  return (
    <OverviewFact label={t("overview.lastDeployment")}>
      <LineButton onClick={() => onTab("deployments")}>
        {current ? (
          <Deployed release={current} dated={wentBack(items) === undefined} />
        ) : (
          <>
            <StatusDot health="warn" />
            {t("recent.deploymentsFailed")}
          </>
        )}
      </LineButton>
    </OverviewFact>
  )
}

function Deployed({
  release,
  dated,
}: {
  release: Schemas.WorkloadRelease
  /** False after going back: the release is older than its last deployment. */
  dated: boolean
}) {
  const t = useT()
  const words = useReleaseWords()
  return (
    <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
      <span className="min-w-0 wrap-anywhere">{words(release) ?? t("deployments.unknown")}</span>
      {dated ? <Ago iso={release.createdAt} className="text-secondary" /> : null}
    </span>
  )
}

function JobImage({ image }: { image?: string | null }) {
  const t = useT()
  if (!image) return null
  return (
    <OverviewFact label={t("overview.image")}>
      <FactValue>
        <ImageRef image={image} />
        <CopyButton value={image} of={t("overview.image")} />
      </FactValue>
    </OverviewFact>
  )
}

/** The objects above it that made it, such as an operator's. */
function CreatedBy({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const owners = useQuery({ ...projectQuery(project), select: (d) => d.owners ?? [] }).data ?? []
  const chain = ownerChain(service, owners)
  if (chain.length === 0) return null
  return (
    <OverviewFact label={t("overview.createdBy")}>
      <FactValue>
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-1.5">
          {chain.map((owner, i) => (
            <span key={owner.id} className="flex min-w-0 items-baseline gap-1.5">
              {i > 0 ? <span aria-hidden="true">←</span> : null}
              <OwnerLink project={project} owner={owner} />
            </span>
          ))}
        </span>
      </FactValue>
    </OverviewFact>
  )
}

/** Opens the owner on the objects page, where its description and YAML are. */
function OwnerLink({ project, owner }: { project: string; owner: Owner }) {
  const t = useT()
  const address = parseObjectKey(owner.id)
  return (
    <Link
      to="/projects/$project/objects"
      params={{ project }}
      search={{ object: address ? objectKey(address) : undefined }}
      className="truncate hover:underline"
      translate="no"
    >
      {kindName(t, owner.kind)} {ownerName(owner)}
    </Link>
  )
}

/** Repository and tag each truncate in proportion to their length, so both stay in view. */
function ImageRef({ image }: { image: string }) {
  const { repository, tag, digest } = imageParts(image)
  const version = tag ? `:${tag}` : digest ? `@${digest.slice(0, 12)}` : ""
  return (
    <span className="flex min-w-0 type-mono" title={image} translate="no">
      <span className="truncate">{repository}</span>
      {version ? <span className="truncate">{version}</span> : null}
    </span>
  )
}

const ALERTS_SHOWN = 3

/** What Falco saw in this service's containers; the project page lists them all. */
function Alerts({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const data = useQuery(projectAlertsQuery(project)).data
  const alerts = data && !data.error ? alertsFor(data.items, service) : []
  if (alerts.length === 0) return null
  return (
    <Group
      id="alerts"
      title={t("alerts.title")}
      action={
        folded(alerts).length > ALERTS_SHOWN ? (
          <Link
            to="/projects/$project"
            params={{ project }}
            className="flex items-center gap-0.5 rounded text-xs font-medium text-secondary hover:text-main"
          >
            {t("common.all")}
            <CaretRightIcon className="size-3.5" aria-hidden="true" />
          </Link>
        ) : undefined
      }
    >
      <div className="flex flex-col gap-2 px-4 py-3">
        <AlertList alerts={alerts} limit={ALERTS_SHOWN} />
        <RecentNote />
      </div>
    </Group>
  )
}

function Related({
  project,
  service,
  services,
  edges,
}: {
  project: string
  service: Service
  services: Service[]
  edges: Edge[]
}) {
  const t = useT()
  const between = edges.filter((e) => !isDomainEdge(e))
  const { upstream, downstream } = neighboursOf(between, service)
  if (upstream.length + downstream.length === 0) return null
  const row = (edge: Edge, direction: "out" | "in") => {
    const { id: otherId, service: other } = otherEnd(edge, direction, services)
    const DirectionIcon = direction === "out" ? ArrowRightIcon : ArrowLeftIcon
    return (
      <div key={edge.id} className="flex items-center gap-2.5 min-h-12 px-4 py-2.5 text-sm">
        <DirectionIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        {other ? (
          <Link
            {...serviceLink(project, other)}
            className="flex shrink-0 items-center gap-2 font-medium hover:underline"
            translate="no"
          >
            <ServiceIcon service={other} size="sm" />
            {other.name}
          </Link>
        ) : (
          <span className="shrink-0 font-mono text-xs" translate="no">
            {otherId}
          </span>
        )}
        <span
          className="min-w-0 flex-1 truncate text-xs text-muted-foreground"
          title={edgeText(edge, t)}
        >
          {edgeText(edge, t)}
        </span>
        {edge.inferred ? (
          <span className="shrink-0 type-meta text-muted-foreground">{t("edge.inferred")}</span>
        ) : null}
      </div>
    )
  }
  return (
    <Group id="related" title={t("connections.title")}>
      {downstream.map((e) => row(e, "out"))}
      {upstream.map((e) => row(e, "in"))}
    </Group>
  )
}
