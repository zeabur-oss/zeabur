import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { lazy, Suspense, useState } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowRightIcon from "~icons/ph/arrow-right"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"

import { projectAlertsQuery, projectQuery, rolloutQuery, traceQuery } from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { CopyButton, More } from "@/components/bits"
import { useBrowserChecks } from "@/components/browser-check"
import { LoadingRows } from "@/components/page"
import { Replicas } from "@/components/replicas"
import { Fact, Facts, Section, Sheet } from "@/components/section"
import { ServiceIcon } from "@/components/service-icon"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectKey, parseObjectKey } from "@/lib/objects"
import { serviceLink } from "@/lib/place"
import { brokenAddresses, unreachedHere, withoutReached } from "@/model/address-reach"
import { alertsFor, folded } from "@/model/alerts"
import { isDomainEdge, neighboursOf, otherEnd, type Edge } from "@/model/connections"
import { edgeText } from "@/model/evidence"
import { overviewOf } from "@/model/overview"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import {
  imageParts,
  isTask,
  statusOf,
  type Event,
  type Network,
  type Service,
} from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { Attention, Underway } from "@/routes/service/attention"
import { Front, PrivateAddresses } from "@/routes/service/front"
import { TaskRuns } from "@/routes/service/task-runs"
import { UsageGlance } from "@/routes/service/usage-glance"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const ReplicaFiles = lazy(() =>
  import("@/routes/service/files").then((m) => ({ default: m.ReplicaFiles })),
)

type OnTab = (place: ServicePlace) => void

/** How the service stands: its release, its addresses, and what the page says of them. */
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
  return {
    rollout: rollout.data,
    trace,
    said,
    problems: [
      ...(service.diagnoses ?? []),
      ...withoutReached(trace.data?.diagnoses ?? [], checks),
    ],
    unreached: unreachedHere(routes, said.waiting, checks),
    broken: brokenAddresses(routes, said.waiting, checks),
  }
}

/** What needs someone, then how the service is reached, what it runs on and what it works with. */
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
  const t = useT()
  const task = isTask(service.kind)
  const { rollout, trace, said, problems, unreached, broken } = useStanding(
    project,
    service,
    events,
  )
  const routes = trace.data?.routes ?? []
  return (
    <div className="flex flex-col gap-8">
      <Attention
        project={project}
        service={service}
        said={said}
        rollout={rollout}
        routes={routes}
        problems={problems}
        unreached={unreached}
        onTab={onTab}
      />
      <Sheet>
        <Underway project={project} service={service} said={said} rollout={rollout} onTab={onTab} />
        <div className="@container">
          <div className="flex min-w-0 flex-col @3xl:flex-row">
            <div className="min-w-0 flex-1 divide-y divide-v2-border">
              <Front
                project={project}
                service={service}
                network={network}
                trace={trace}
                waiting={said.waiting}
                troubled={broken}
                onTab={onTab}
              />
              <ServiceFacts
                project={project}
                service={service}
                routes={routes}
                warnings={said.warnings.length}
                onTab={onTab}
              />
            </div>
            {task ? null : (
              <UsageGlance
                project={project}
                service={service}
                action={<More onClick={() => onTab("usage")}>{t("tab.usage")}</More>}
              />
            )}
          </div>
        </div>
      </Sheet>
      {service.kind === "CronJob" ? <TaskRuns project={project} service={service} /> : null}
      <ReplicasAndFiles project={project} service={service} onTab={onTab} />
      <Alerts project={project} service={service} />
      <Related project={project} service={service} services={services} edges={edges} />
    </div>
  )
}

/** The replicas, and the files of the one whose Files is pressed. */
function ReplicasAndFiles({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: OnTab
}) {
  const t = useT()
  const [files, setFiles] = useState<string>()
  const status = statusOf(service)
  if (status.desired === undefined && service.pods.length === 0) return null
  return (
    <>
      <Replicas
        project={project}
        service={service}
        onFiles={setFiles}
        action={
          service.kind === "Deployment" || service.kind === "StatefulSet" ? (
            <More onClick={() => onTab("compute")}>{t("overview.replicaSettings")}</More>
          ) : undefined
        }
      >
        {status.unchecked ? <Unchecked onTab={onTab} /> : null}
      </Replicas>
      <Drawer
        open={files !== undefined}
        onOpenChange={(next) => {
          if (!next) setFiles(undefined)
        }}
        title={t("tab.files")}
        closeLabel={t("common.close")}
        size="xl"
      >
        {files ? (
          <Suspense fallback={<LoadingRows label={t("files.loading")} />}>
            <ReplicaFiles project={project} service={service} first={files} />
          </Suspense>
        ) : null}
      </Drawer>
    </>
  )
}

function Unchecked({ onTab }: { onTab: OnTab }) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-1 px-5 py-3 type-body text-secondary">
      <p className="min-w-0 flex-1 basis-60">{t("status.uncheckedWhy")}</p>
      <More onClick={() => onTab("health-checks")}>{t("status.addTrafficCheck")}</More>
    </div>
  )
}

/** Its private addresses, what it runs, which tool manages it and where its documentation is. */
function ServiceFacts({
  project,
  service,
  routes,
  warnings,
  onTab,
}: {
  project: string
  service: Service
  routes: Parameters<typeof PrivateAddresses>[0]["routes"]
  /** How many warning events no diagnosis explains. */
  warnings: number
  onTab: OnTab
}) {
  const t = useT()
  const owners = useQuery({ ...projectQuery(project), select: (d) => d.owners ?? [] }).data ?? []
  const chain = ownerChain(service, owners)
  const { image, documentation } = service
  const { tool } = service.provenance
  return (
    <Facts>
      <PrivateAddresses routes={routes} />
      {image ? (
        <Fact label={t("overview.image")} action={<ImageAction service={service} onTab={onTab} />}>
          <ImageRef image={image} />
          <CopyButton value={image} of={t("overview.image")} />
        </Fact>
      ) : null}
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
    </Facts>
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
