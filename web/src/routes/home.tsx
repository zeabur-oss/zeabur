import { useQueries, useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, useNavigate } from "@tanstack/react-router"
import { useEffect, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import {
  clusterIncidentsQuery,
  clusterQuery,
  nodesQuery,
  projectQuery,
  projectsQuery,
  recentWarningsQuery,
  upgradesQuery,
} from "@/api/queries"
import { Ago } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { IncidentGroupRow, isTakenDown, takenDown } from "@/components/incident"
import { groupIncidents, type IncidentGroup } from "@/model/incidents"
import { ProblemRow } from "@/components/problem-row"
import { StatusDot, StatusPill } from "@/components/status"
import { UnreachableBanner, useReachability } from "@/components/unreachable"
import { Card, CardContent, CardHeader, CardTitle } from "@zeabur-oss/design-system/components/card"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { lastKnown, rememberKnown } from "@/lib/last-known"
import { serviceLink } from "@/lib/place"
import { originOf, originRank, type Layer } from "@/model/origin"
import { mayAdoptNone, otherNamespaces, projectRank, readable } from "@/model/project"
import {
  byHealth,
  needsAttention,
  statusOf,
  type Event,
  type Health,
  type Service,
} from "@/model/service"
import { severity } from "@/model/severity"
import { ProjectCollection, ProjectViewSwitch } from "@/components/project-card"
import { AttentionRow, useAttention, type ClusterItem } from "@/routes/cluster/attention"
import { Forbidden } from "@/routes/cluster/forbidden"
import { useUpgradeBadge } from "@/routes/cluster/upgrade"
import { OtherNamespaces } from "@/routes/projects"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

type ProjectItem = Schemas.ProjectSummary

const homeRoute = getRouteApi("/")

const PROJECTS_SHOWN = 9
const WARNINGS_SHOWN = 5
/** Namespaces offered for adoption on an empty Home. */
const OFFERED = 5

export function HomePage() {
  const t = useT()
  const reach = useReachability()
  const projects = useQuery(projectsQuery)
  const items = readable(projects.data?.items ?? [])
  const adopted = items.filter((p) => p.adopted)
  const problems = useProblems(adopted)
  const shown = adopted.toSorted(byProjectHealth).slice(0, PROJECTS_SHOWN)
  useEffect(() => {
    if (projects.data)
      rememberKnown({
        projects: readable(projects.data.items)
          .filter((p) => p.adopted)
          .toSorted(byProjectHealth)
          .slice(0, PROJECTS_SHOWN),
      })
  }, [projects.data])
  if (reach.down)
    return (
      <PageColumn gap="lg" className="mt-6 mb-12 md:mt-10">
        <PageHeader title={t("home.title")} />
        <UnreachableBanner />
        <LastKnown />
      </PageColumn>
    )
  return (
    <PageColumn gap="lg" className="mt-6 mb-12 md:mt-10">
      <div className="flex flex-col gap-2">
        <PageHeader title={t("home.title")} />
        <StateLine
          adopted={adopted}
          pending={projects.isPending || problems.pending}
          failed={projects.isError}
          problems={problems}
        />
      </div>
      {projects.isPending ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : (
        <>
          <ProjectsSection
            items={items}
            total={adopted.length}
            shown={shown}
            error={projects.error}
          />
          <HomeProblems problems={problems} adopted={adopted} />
        </>
      )}
    </PageColumn>
  )
}

function HomeProblems({ problems, adopted }: { problems: Problems; adopted: ProjectItem[] }) {
  if (problems.pending) return null
  return (
    <>
      <ProblemsSection problems={problems} />
      <WarningsSection adopted={adopted} />
    </>
  )
}

/** While the cluster does not answer: the projects as this browser last saw them, greyed. */
function LastKnown() {
  const t = useT()
  const search = homeRoute.useSearch()
  const navigate = useNavigate({ from: "/" })
  const known = lastKnown()
  const projects = known.projects ?? []
  if (projects.length === 0) return null
  return (
    <section aria-labelledby="home-projects" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h2 id="home-projects" className="type-heading">
          {t("shell.projects")}
        </h2>
        <span className="type-meta text-muted-foreground">
          {t("home.lastKnown")}
          {known.at ? (
            <>
              {t("common.sep")}
              <Ago iso={new Date(known.at).toISOString()} />
            </>
          ) : null}
        </span>
      </div>
      <div className="opacity-60 grayscale">
        <ProjectCollection
          projects={projects}
          label={t("shell.projects")}
          offline
          search={search}
          onSearch={(patch) =>
            void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
          }
        />
      </div>
    </section>
  )
}

interface Found {
  project: string
  service: Service
}

interface Problems {
  /** Still reading the documents of the projects in trouble. */
  pending: boolean
  incidents: IncidentGroup[]
  /** Nodes down, full or under pressure, by outcome, that no incident above explains, and a
   * known vulnerability in Zeabur itself. */
  nodes: ClusterItem[]
  /** Cluster warnings that take nothing down yet: a count and a link. */
  notices: number
  byOrigin: { origin: Layer; items: Found[] }[]
  rolling: Found[]
  count: number
  health: Health
  /** Projects in trouble whose document could not be read: their problems are not listed. */
  unchecked: number
  /** The cluster-wide causes could not all be read. */
  incidentsUnchecked: boolean
}

/** Every problem once, by where it comes from: a cause in the cluster shows once, with the
 * services it takes down under it. */
function useProblems(adopted: ProjectItem[]): Problems {
  const attention = useAttention()
  const incidentList = useQuery(clusterIncidentsQuery)
  const incidents = incidentList.data?.items ?? []
  const { found, pending, unchecked } = useTroubledServices(adopted)
  const { byOrigin, rolling } = groupServiceProblems(found, takenDown(incidents))
  const { nodes, notices } = clusterProblems(attention.items, incidents)
  const groups = groupIncidents(incidents)
  const listed = byOrigin.flatMap((g) => g.items)
  return {
    pending: pending || incidentList.isPending || attention.pending,
    incidents: groups,
    nodes,
    notices,
    byOrigin,
    rolling,
    count: groups.length + nodes.length + listed.length,
    health: problemHealth(groups, nodes, listed),
    unchecked,
    incidentsUnchecked:
      (incidentList.data?.errors.length ?? 0) > 0 ||
      (incidentList.isError && !isUnreachable(incidentList.error)),
  }
}

function problemHealth(
  incidents: IncidentGroup[],
  nodes: ClusterItem[],
  services: Found[],
): Health {
  if (incidents.length > 0) return "fail"
  if (nodes.some((i) => i.health === "fail")) return "fail"
  return services.some((f) => statusOf(f.service).health === "fail") ? "fail" : "warn"
}

function useTroubledServices(adopted: ProjectItem[]) {
  const troubled = adopted.filter((p) =>
    (p.services ?? []).some((s) => s.health !== "ok" && s.health !== "idle"),
  )
  const documents = useQueries({
    queries: troubled.map((p) => projectQuery(p.name)),
  })
  return {
    found: documents.flatMap((d, i) =>
      (d.data?.services ?? []).map((service) => ({ project: troubled[i]?.name ?? "", service })),
    ),
    pending: documents.some((d) => d.isPending),
    unchecked: documents.filter((d) => d.isError).length,
  }
}

function groupServiceProblems(found: Found[], down: ReturnType<typeof takenDown>) {
  const origins = new Map<Layer, Found[]>()
  const rolling: Found[] = []
  for (const f of found) {
    const status = statusOf(f.service)
    if (status.health === "progress") {
      rolling.push(f)
      continue
    }
    if (!needsAttention(status)) continue
    if (isTakenDown(down, f.project, f.service) || f.service.diagnoses?.some((d) => d.incident))
      continue
    const first = f.service.diagnoses?.[0]
    const origin = first ? originOf(first).origin : "unknown"
    origins.set(origin, [...(origins.get(origin) ?? []), f])
  }
  const byOrigin = [...origins.entries()]
    .map(([origin, items]) => ({ origin, items: items.toSorted(byFound) }))
    .toSorted((a, b) => originRank[a.origin] - originRank[b.origin])
  return { byOrigin, rolling: rolling.toSorted(byFound) }
}

function clusterProblems(items: ClusterItem[], incidents: Schemas.Incident[]) {
  const reported = new Set(
    incidents.filter((i) => i.kind === "nodeNotReady").map((i) => i.cause.params?.node),
  )
  const explained = (item: ClusterItem) =>
    item.nodes.length > 0 && item.nodes.every((node) => reported.has(node))
  const open = items.filter((i) => (i.health === "fail" || i.health === "warn") && !explained(i))
  const nodes = open.filter((i) => i.problem || i.lift)
  return { nodes, notices: open.length - nodes.length }
}

const byFound = (a: Found, b: Found) =>
  byHealth(a.service, b.service) ||
  a.project.localeCompare(b.project) ||
  a.service.name.localeCompare(b.service.name)

function StateLine({
  adopted,
  pending,
  failed,
  problems,
}: {
  adopted: ProjectItem[]
  pending: boolean
  failed: boolean
  problems: Problems
}) {
  const t = useT()
  const cluster = useQuery(clusterQuery)
  // The projects section says why the list could not be read.
  if (failed) return null
  return (
    <section aria-label={t("home.status")} className="flex flex-col gap-x-4 lg:flex-row">
      {pending || cluster.isPending ? (
        <>
          <Skeleton className="h-(--type-body-leading) w-72 max-w-full" />
          <Skeleton className="h-(--type-body-leading) w-56 max-w-full lg:hidden" />
        </>
      ) : (
        <StateSummary adopted={adopted} problems={problems} cluster={cluster.data} />
      )}
    </section>
  )
}

function StateSummary({
  adopted,
  problems,
  cluster,
}: {
  adopted: ProjectItem[]
  problems: Problems
  cluster?: Schemas.Cluster
}) {
  const t = useT()
  const { text, health } = homeState(t, adopted, problems)
  const rolling = problems.rolling.length
  const sentence = t("common.sentences", [
    text,
    rolling ? t("home.state.rolling", rolling) : undefined,
  ])
  return (
    <>
      <p className="flex h-(--type-body-leading) min-w-0 items-center gap-2 type-body font-medium">
        <StatusDot health={health} />
        <span className="truncate" title={sentence}>
          {sentence}
        </span>
      </p>
      <ClusterFacts cluster={cluster} />
    </>
  )
}

function homeState(
  t: ReturnType<typeof useT>,
  adopted: ProjectItem[],
  problems: Problems,
): { text?: string; health: Health } {
  if (problems.count > 0) {
    const only = problems.count === 1 ? problems.nodes[0] : undefined
    return {
      text: only ? t("home.state.node", only.text) : t("home.state.problems", problems.count),
      health: problems.health,
    }
  }
  if (problems.unchecked > 0)
    return { text: t("home.state.unchecked", problems.unchecked), health: "warn" }
  if (adopted.length === 0) return { text: t("home.state.empty"), health: "idle" }
  if (problems.rolling.length > 0) return { health: "progress" }
  const services = adopted.reduce((n, p) => n + (p.health?.services ?? 0), 0)
  return { text: t("home.state.fine", services, adopted.length), health: "ok" }
}

function ClusterFacts({ cluster }: { cluster?: Schemas.Cluster }) {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  const upgrades = useQuery(upgradesQuery)
  const badge = useUpgradeBadge(upgrades.data)
  const items = nodes.data?.items
  const version = kubernetesVersion(cluster)
  const name = cluster?.name ?? t("shell.cluster")
  const hasFacts = version || items || badge
  return (
    <span className="flex h-(--type-body-leading) min-w-0 items-center gap-2 type-meta text-muted-foreground lg:empty:hidden">
      {hasFacts && (
        <Link
          to="/cluster"
          className="truncate font-medium text-foreground hover:underline"
          title={name}
          translate={cluster ? "no" : undefined}
        >
          {name}
        </Link>
      )}
      {version ? (
        <span className="truncate type-mono" title={version} translate="no">
          {version}
        </span>
      ) : null}
      <ClusterNodeCount items={items} />
      <ClusterUpgradeBadge badge={badge} />
    </span>
  )
}

function kubernetesVersion(cluster?: Schemas.Cluster) {
  const version = cluster?.kubernetesVersion.split("+")[0]
  return version && [cluster?.distribution, version].filter(Boolean).join(" ")
}

function ClusterUpgradeBadge({ badge }: { badge: ReturnType<typeof useUpgradeBadge> }) {
  if (!badge) return null
  return (
    <StatusPill health={badge.health} size="sm" className="min-w-0 shrink justify-start">
      <span className="truncate" title={badge.text}>
        {badge.text}
      </span>
    </StatusPill>
  )
}

function ClusterNodeCount({ items }: { items?: Schemas.NodeList["items"] }) {
  const t = useT()
  if (!items?.length) return null
  const ready = items.filter(
    (node) => !node.issues.some((issue) => issue.kind === "notReady"),
  ).length
  const text = t("home.nodesReady", ready, items.length)
  return (
    <span className="truncate" title={text}>
      {text}
    </span>
  )
}

function ProblemsSection({ problems }: { problems: Problems }) {
  const t = useT()
  if (problems.count === 0 && problems.rolling.length === 0)
    return <ProblemNotices problems={problems} />
  return (
    <section aria-labelledby="home-problems" className="flex flex-col gap-3">
      <h2 id="home-problems" className="type-heading">
        {t("home.problems")}
      </h2>
      {problems.incidents.length > 0 ? (
        <Group
          title={t("incident.title")}
          hint={t("incident.hint")}
          count={problems.incidents.length}
        >
          {problems.incidents.map((group) => (
            <IncidentGroupRow key={group.key} group={group} />
          ))}
        </Group>
      ) : null}
      {problems.nodes.length > 0 ? (
        <Group title={t("cluster.title")} count={problems.nodes.length}>
          {problems.nodes.map((item) => (
            <AttentionRow key={item.key} item={item} inset />
          ))}
        </Group>
      ) : null}
      {problems.byOrigin.map(({ origin, items }) => (
        <Group
          key={origin}
          title={t(`origin.${origin}`)}
          hint={t(`origin.${origin}.hint`)}
          count={items.length}
        >
          {items.map((f) => (
            <ProblemRow key={f.service.id} project={f.project} service={f.service} showProject />
          ))}
        </Group>
      ))}
      <Unchecked problems={problems} />
      {problems.notices > 0 ? <Notices count={problems.notices} /> : null}
      {problems.rolling.length > 0 ? (
        <Group title={t("home.inProgress")} count={problems.rolling.length}>
          {problems.rolling.map((f) => (
            <ProblemRow key={f.service.id} project={f.project} service={f.service} showProject />
          ))}
        </Group>
      ) : null}
    </section>
  )
}

function ProblemNotices({ problems }: { problems: Problems }) {
  if (problems.notices === 0 && problems.unchecked === 0 && !problems.incidentsUnchecked)
    return null
  return (
    <div className="flex flex-col gap-2">
      <Unchecked problems={problems} />
      {problems.notices > 0 && <Notices count={problems.notices} />}
    </div>
  )
}

/** What Home could not check, so a quiet page is not read as a healthy one. */
function Unchecked({ problems }: { problems: Problems }) {
  const t = useT()
  if (problems.unchecked === 0 && !problems.incidentsUnchecked) return null
  return (
    <ul className="flex flex-col gap-1 type-meta text-muted-foreground">
      {problems.unchecked > 0 ? (
        <li className="flex items-center gap-2">
          <StatusDot health="idle" />
          {t("home.unchecked", problems.unchecked)}
          <Link to="/projects" className="text-foreground hover:underline">
            {t("shell.projects")}
          </Link>
        </li>
      ) : null}
      {problems.incidentsUnchecked ? (
        <li className="flex items-center gap-2">
          <StatusDot health="idle" />
          {t("home.incidentsUnchecked")}
        </li>
      ) : null}
    </ul>
  )
}

function Notices({ count }: { count: number }) {
  const t = useT()
  return (
    <p className="flex items-center gap-2 type-meta text-muted-foreground">
      <StatusDot health="warn" />
      {t("home.clusterNotices", count)}
      <Link to="/cluster" className="text-foreground hover:underline">
        {t("shell.cluster")}
      </Link>
    </p>
  )
}

function Group({
  title,
  hint,
  count,
  children,
}: {
  title: string
  hint?: string
  count?: number
  children: ReactNode
}) {
  return (
    <Card variant="list">
      <CardHeader className="flex items-center">
        <CardTitle>
          <span className="flex flex-wrap items-baseline gap-x-2.5">
            <h3 className="font-semibold">{title}</h3>
            {count !== undefined ? (
              <span className="type-meta font-normal text-muted-foreground">{count}</span>
            ) : null}
            {hint ? (
              <span className="type-meta font-normal text-muted-foreground">{hint}</span>
            ) : null}
          </span>
        </CardTitle>
      </CardHeader>
      <CardContent>
        <ul className="flex flex-col">{children}</ul>
      </CardContent>
    </Card>
  )
}

function byProjectHealth(a: ProjectItem, b: ProjectItem): number {
  return projectRank(a) - projectRank(b) || a.name.localeCompare(b.name)
}

/** No project yet: the namespaces that could be one, each with Adopt. Nothing for a person who may not create projects: adopting a namespace creates one. */
function Offered({ items }: { items: ProjectItem[] }) {
  const t = useT()
  if (mayAdoptNone(items)) return null
  return (
    <section aria-labelledby="home-offered" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h2 id="home-offered" className="type-heading">
          {t("home.adoptTitle")}
        </h2>
        <span className="type-meta text-muted-foreground">{t("cluster.noProjectsBody")}</span>
      </div>
      <OtherNamespaces namespaces={otherNamespaces(items, false)} limit={OFFERED} />
    </section>
  )
}

function ProjectsSection({
  items,
  total,
  shown,
  error,
}: {
  items: ProjectItem[]
  total: number
  shown: ProjectItem[]
  error: Error | null
}) {
  const t = useT()
  const search = homeRoute.useSearch()
  const navigate = useNavigate({ from: "/" })
  if (!error && total === 0) return <Offered items={items} />
  return (
    <section aria-labelledby="home-projects" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-2">
        <h2 id="home-projects" className="type-heading">
          {t("shell.projects")}
        </h2>
        {error ? null : <span className="type-meta text-muted-foreground">{total}</span>}
        <div className="ml-auto flex items-center gap-3">
          <Link to="/projects" className="type-meta text-secondary hover:text-main">
            {t("home.allProjects")}
          </Link>
          <ProjectViewSwitch />
        </div>
      </div>
      {error ? (
        isStatus(error, 403) ? (
          <Forbidden
            error={error}
            what={t("cluster.whatProjects")}
            missing={[{ group: "", resources: ["namespaces"] }]}
            role="overview"
          />
        ) : (
          <Problem error={error} />
        )
      ) : (
        <ProjectCollection
          projects={shown}
          label={t("shell.projects")}
          search={search}
          onSearch={(patch) =>
            void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
          }
        />
      )}
    </section>
  )
}

interface Folded {
  key: string
  namespace?: string
  event: Event
  count: number
}

/** A pod's warnings stay under the pod: the events read does not say which workload owns it. */
function fold(events: Event[]): Folded[] {
  const folded = new Map<string, Folded>()
  for (const event of events) {
    const namespace = event.origin.namespace ?? event.regarding?.namespace ?? undefined
    const object = event.regarding ? `${event.regarding.kind}/${event.regarding.name}` : ""
    const key = `${namespace ?? ""}/${object}/${event.reason}`
    const seen = folded.get(key)
    if (seen) seen.count += event.count
    else folded.set(key, { key, namespace, event, count: event.count })
  }
  return [...folded.values()]
}

const workloadKinds = new Set(["Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob"])

function WarningsSection({ adopted }: { adopted: ProjectItem[] }) {
  const t = useT()
  const warnings = useQuery(recentWarningsQuery)
  if (warnings.isError && isStatus(warnings.error, 403)) return null
  return (
    <section aria-labelledby="home-warnings" className="flex flex-col gap-2">
      <h2 id="home-warnings" className="type-heading">
        {t("cluster.warnings")}
      </h2>
      {warnings.isPending ? (
        <LoadingRows label={t("common.loading")} rows={2} />
      ) : warnings.isError ? (
        <Problem error={warnings.error} />
      ) : (
        <WarningList events={warnings.data.items} adopted={adopted} />
      )}
    </section>
  )
}

function WarningList({ events, adopted }: { events: Event[]; adopted: ProjectItem[] }) {
  const t = useT()
  const folded = fold(events)
  const rows = folded.slice(0, WARNINGS_SHOWN)
  const services = new Map(
    adopted.flatMap((p) => (p.services ?? []).map((s) => [`${p.name}/${s.kind}/${s.name}`, s])),
  )
  if (rows.length === 0)
    return (
      <p className="flex items-center gap-2 text-muted-foreground">
        <StatusDot health="ok" />
        {t("cluster.noWarnings")}
      </p>
    )
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {folded.length > rows.length
          ? t("home.showWarningsOf", rows.length, folded.length)
          : t("home.showWarnings", rows.length)}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className="mt-2 flex flex-col">
          {rows.map((row) => (
            <WarningRow key={row.key} row={row} services={services} />
          ))}
        </ul>
        {folded.length > rows.length ? (
          <Link
            to="/cluster"
            hash="cluster-warnings"
            className="mt-1 inline-block type-meta text-secondary hover:text-main"
          >
            {t("home.allWarnings", folded.length)}
          </Link>
        ) : null}
      </CollapsibleContent>
    </Collapsible>
  )
}

function WarningRow({
  row,
  services,
}: {
  row: Folded
  services: ReadonlyMap<string, Pick<Service, "kind" | "name">>
}) {
  return (
    <li className="flex flex-wrap items-baseline gap-x-4 gap-y-0.5 border-t border-rule py-2.5 md:grid md:grid-cols-warning">
      <WarningTarget row={row} services={services} />
      <span className="min-w-0 truncate" title={row.event.note}>
        <span className="font-semibold" translate="no">
          {row.event.reason}
        </span>
        {row.count > 1 ? (
          <span className="type-meta text-muted-foreground"> ×{row.count}</span>
        ) : null}
        {row.event.note ? <span className="text-muted-foreground"> {row.event.note}</span> : null}
      </span>
      <Ago iso={row.event.lastSeenAt} className="type-meta text-muted-foreground" />
    </li>
  )
}

function WarningTarget({
  row,
  services,
}: {
  row: Folded
  services: ReadonlyMap<string, Pick<Service, "kind" | "name">>
}) {
  const t = useT()
  const regarding = row.event.regarding
  const name = regarding?.name
  const namespace = row.namespace
  const service =
    namespace && regarding && workloadKinds.has(regarding.kind)
      ? services.get(`${namespace}/${regarding.kind}/${regarding.name}`)
      : undefined
  return (
    <span className="flex min-w-0 items-center gap-1.5">
      <StatusDot health={severity.warningEvent} className="shrink-0" />
      {namespace && <WarningNamespace namespace={namespace} />}
      {service && namespace ? (
        <Link
          {...serviceLink(namespace, service, { tab: "events" })}
          className="min-w-0 truncate font-medium hover:underline"
          translate="no"
          title={name}
        >
          {name}
        </Link>
      ) : (
        <span className="min-w-0 truncate font-medium" translate="no" title={name}>
          {name}
        </span>
      )}
      {regarding ? (
        <span className="shrink-0 whitespace-nowrap type-meta text-muted-foreground" translate="no">
          {kindName(t, regarding.kind)}
        </span>
      ) : null}
    </span>
  )
}

function WarningNamespace({ namespace }: { namespace: string }) {
  return (
    <>
      <Link
        to="/projects/$project"
        params={{ project: namespace }}
        search={{ events: "all" }}
        className="max-w-1/2 min-w-0 truncate type-meta text-muted-foreground hover:text-foreground hover:underline"
        translate="no"
        title={namespace}
      >
        {namespace}
      </Link>
      <span aria-hidden="true" className="shrink-0 type-meta text-muted-foreground">
        /
      </span>
    </>
  )
}
