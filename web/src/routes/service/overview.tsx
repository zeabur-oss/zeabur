import { useQuery } from "@tanstack/react-query"
import type { Schemas } from "@/api/client"
import { Link } from "@tanstack/react-router"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowRightIcon from "~icons/ph/arrow-right"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"

import {
  projectAlertsQuery,
  projectQuery,
  releasesQuery,
  rolloutQuery,
  traceQuery,
} from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { Ago, CopyButton, More } from "@/components/bits"
import { useBrowserChecks } from "@/components/browser-check"
import { Fact, Facts, Section, Sheet } from "@/components/section"
import { ServiceIcon } from "@/components/service-icon"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectKey, parseObjectKey } from "@/lib/objects"
import { serviceLink } from "@/lib/place"
import { problemsByDomain, unreachedHere, withoutReached } from "@/model/address-reach"
import { alertsFor, folded } from "@/model/alerts"
import { isDomainEdge, neighboursOf, otherEnd, type Edge } from "@/model/connections"
import { edgeText } from "@/model/evidence"
import { overviewOf } from "@/model/overview"
import { wentBack } from "@/model/recent"
import { hasUsage, templateAmounts } from "@/model/usage"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import {
  imageParts,
  isTask,
  needsAttention,
  statusOf,
  type Event,
  type Network,
  type Service,
} from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { Addresses } from "@/routes/service/addresses"
import { LogTail } from "@/routes/service/log-tail"
import { useRecentHistory } from "@/routes/service/recent-history"
import { useReleaseWords } from "@/routes/service/release-words"
import { ServiceHistory, UsageFacts } from "@/routes/service/service-history"
import { StatusCard } from "@/routes/service/status-card"
import { TaskFacts, TaskRuns } from "@/routes/service/task-runs"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type OnTab = (place: ServicePlace) => void

/** How the service stands: its release, its addresses, and what is wrong with either. */
function useStanding(project: string, service: Service, events: Event[]) {
  const task = isTask(service.kind)
  const rollout = useQuery({
    ...rolloutQuery(project, service.kind, service.name),
    enabled: !task,
  })
  const trace = useQuery(traceQuery(project, service.kind, service.name))
  const routes = trace.data?.routes ?? []
  const said = overviewOf(
    {
      diagnoses: service.diagnoses,
      stopped: service.replicas?.desired === 0,
      replicas: service.replicas,
    },
    task ? undefined : rollout.data,
    routes,
    events,
  )
  const browser = useBrowserChecks()
  const checks = (address: string) => {
    const route = routes.find((r) => r.kind === "domain" && r.address === address)
    return browser(address, route?.hops.some((h) => h.step === "certificate") ?? false)
  }
  const { ofDomains, others } = problemsByDomain(
    withoutReached(trace.data?.diagnoses ?? [], checks),
    routes,
  )
  return {
    rollout: rollout.data,
    trace,
    said,
    problems: [...(service.diagnoses ?? []), ...others],
    ofDomains,
    unreached: new Set(unreachedHere(routes, said.waiting, checks).map((r) => r.address)),
  }
}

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
  const recent = useRecentHistory(
    project,
    runsOn ? service : undefined,
    needsAttention(statusOf(service)),
  )
  const drawn = ["installed", "empty", "loading"].includes(recent.state)
  return (
    <div className="flex flex-col gap-8">
      <Sheet>
        <StatusCard
          project={project}
          service={service}
          said={said}
          rollout={rollout}
          routes={trace.data?.routes ?? []}
          problems={problems}
          onTab={onTab}
        />
        <Facts>
          <Addresses
            project={project}
            service={service}
            network={network}
            trace={trace}
            waiting={said.waiting}
            problems={ofDomains}
            unreached={unreached}
            onTab={onTab}
          />
          {service.schedule ? <TaskFacts project={project} service={service} /> : null}
          <LastDeployment project={project} service={service} onTab={onTab} />
          {runsOn && !drawn ? (
            <UsageFacts
              project={project}
              pods={service.pods}
              limits={templateAmounts(service).limits}
              onTab={onTab}
            />
          ) : null}
          <ServiceFacts
            project={project}
            service={service}
            warnings={said.warnings.length}
            onTab={onTab}
          />
        </Facts>
      </Sheet>
      <LogTail project={project} service={service} />
      {runsOn ? (
        <ServiceHistory project={project} service={service} recent={recent} onTab={onTab} />
      ) : null}
      {service.kind === "CronJob" ? <TaskRuns project={project} service={service} /> : null}
      <Alerts project={project} service={service} />
      <Related project={project} service={service} services={services} edges={edges} />
    </div>
  )
}

/** What the last deployment changed, with the image it runs. */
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
  const { image } = service
  const current = currentOf(releases.data?.items)
  const known = current !== undefined || releases.isError
  if (!image && !known) return null
  return (
    <Fact
      label={t(known ? "overview.lastDeployment" : "overview.image")}
      action={<ImageAction service={service} onTab={onTab} />}
      tall={known}
    >
      <span className="flex min-w-0 flex-col gap-1">
        {known ? (
          <Deployed release={current} releases={releases.data?.items ?? []} onTab={onTab} />
        ) : null}
        <CopiedImage image={image} />
      </span>
    </Fact>
  )
}

function CopiedImage({ image }: { image?: string | null }) {
  const t = useT()
  if (!image) return null
  return (
    <span className="flex min-w-0 items-center gap-1.5 text-secondary">
      <ImageRef image={image} />
      <CopyButton value={image} of={t("overview.image")} />
    </span>
  )
}

const currentOf = (releases: Schemas.WorkloadRelease[] = []) =>
  releases.find((r) => r.current) ?? releases[0]

function Deployed({
  release,
  releases,
  onTab,
}: {
  /** Unset when the releases could not be read. */
  release?: Schemas.WorkloadRelease
  releases: Schemas.WorkloadRelease[]
  onTab: OnTab
}) {
  const t = useT()
  const words = useReleaseWords()
  if (!release)
    return (
      <span className="flex items-center gap-2 text-secondary">
        <StatusDot health="warn" />
        {t("recent.deploymentsFailed")}
      </span>
    )
  return (
    <button
      type="button"
      onClick={() => onTab("deployments")}
      className="flex min-w-0 flex-wrap items-baseline gap-x-2 rounded text-left hover:underline"
    >
      {words(release) ?? t("deployments.unknown")}
      {wentBack(releases) === undefined ? (
        <Ago iso={release.createdAt} className="text-secondary" />
      ) : null}
    </button>
  )
}

/** What created it, which tool manages it, where its documentation is, and its warnings. */
function ServiceFacts({
  project,
  service,
  warnings,
  onTab,
}: {
  project: string
  service: Service
  /** How many warning events no diagnosis explains. */
  warnings: number
  onTab: OnTab
}) {
  const t = useT()
  const owners = useQuery({ ...projectQuery(project), select: (d) => d.owners ?? [] }).data ?? []
  const chain = ownerChain(service, owners)
  const { documentation } = service
  const { tool } = service.provenance
  return (
    <>
      {chain.length > 0 ? (
        <Fact label={t("overview.createdBy")}>
          <span className="flex min-w-0 flex-wrap items-baseline gap-x-1.5">
            {chain.map((owner, i) => (
              <span key={owner.id} className="flex min-w-0 items-baseline gap-1.5">
                {i > 0 ? <span aria-hidden="true">←</span> : null}
                <OwnerLink project={project} owner={owner} />
              </span>
            ))}
          </span>
        </Fact>
      ) : null}
      {tool ? (
        <Fact label={t("overview.managedBy")}>
          <Tooltip content={t("common.managedByDetail", tool)}>
            <span className="cursor-help truncate">{tool}</span>
          </Tooltip>
        </Fact>
      ) : null}
      {documentation ? (
        <Fact label={t("overview.documentation")}>
          <a
            href={documentation}
            target="_blank"
            rel="noreferrer noopener"
            className="inline-flex min-w-0 items-center gap-1 hover:underline"
          >
            <span className="truncate" translate="no">
              {documentationLabel(documentation)}
            </span>
            <ArrowSquareOutIcon className="size-3 shrink-0" aria-hidden="true" />
            <span className="sr-only">{t("settings.opensInNewTab")}</span>
          </a>
        </Fact>
      ) : null}
      {warnings > 0 ? (
        <Fact
          label={t("overview.warnings")}
          action={<More onClick={() => onTab("deployments")}>{t("overview.seeDeployments")}</More>}
        >
          {t("overview.recentWarnings", warnings)}
        </Fact>
      ) : null}
    </>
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

/** A documentation URL without its scheme and trailing slash: `oss.zeabur.com/catalog/…`. */
function documentationLabel(url: string): string {
  return url.replace(/^https:\/\//, "").replace(/\/$/, "")
}

function ImageAction({ service, onTab }: { service: Service; onTab: OnTab }) {
  const t = useT()
  if (service.kind === "Job" || service.provenance.tool) return null
  const failed = ["ImagePullBackOff", "ErrImagePull", "InvalidImageName"].includes(
    statusOf(service).reason ?? "",
  )
  return <More onClick={() => onTab("images")}>{t(failed ? "images.fix" : "images.update")}</More>
}

/** Repository and tag each truncate in proportion to their length, so both stay in view. */
function ImageRef({ image }: { image: string }) {
  const { repository, tag, digest } = imageParts(image)
  const version = tag ? `:${tag}` : digest ? `@${digest.slice(0, 12)}` : ""
  return (
    <span className="flex min-w-0 font-mono" title={image} translate="no">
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
    <Section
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
      <div className="flex flex-col gap-2 px-5 py-3">
        <AlertList alerts={alerts} limit={ALERTS_SHOWN} />
        <RecentNote />
      </div>
    </Section>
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
      <div key={edge.id} className="flex items-center gap-2.5 min-h-12 px-5 py-2.5 text-sm">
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
    <Section id="related" title={t("connections.title")}>
      {downstream.map((e) => row(e, "out"))}
      {upstream.map((e) => row(e, "in"))}
    </Section>
  )
}
