import { useQueries, useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useEffect } from "react"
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
import { NewProjectButton } from "@/components/new-project"
import { Problem } from "@/components/problem"
import { FoldedRows, PageState, Section, Sheet } from "@/components/section"
import { IncidentEntry, isTakenDown, takenDown } from "@/components/incident"
import { groupIncidents, type IncidentGroup } from "@/model/incidents"
import { ProblemEntry } from "@/components/problem-row"
import { StatusDot, useStatusWord } from "@/components/status"
import { UnreachableBanner, useReachability } from "@/components/unreachable"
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
import { openedProjects } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { mayAdoptNone, otherNamespaces, projectRank, projectTitle, readable } from "@/model/project"
import {
  byHealth,
  healthRank,
  needsAttention,
  statusOf,
  type Event,
  type Health,
  type Service,
} from "@/model/service"
import { severity } from "@/model/severity"
import { ProjectCells, SeenProject } from "@/components/project-card"
import { AttentionEntry, useAttention, type ClusterItem } from "@/routes/cluster/attention"
import { Forbidden } from "@/routes/cluster/forbidden"
import { useUpgradeBadge } from "@/routes/cluster/upgrade"
import { OtherNamespaces } from "@/routes/projects"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { ClusterTotals, readyNodes } from "@/routes/cluster/totals"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

type ProjectItem = Schemas.ProjectSummary

const homeRoute = getRouteApi("/")

const PROJECTS_SHOWN = 6
const PROBLEMS_SHOWN = 5
const ROLLING_SHOWN = 3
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
  // For comparing the two directions; goes away with the one not chosen.
  const all = homeRoute.useSearch().view === "all"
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
      <PageColumn gap="lg" className="mt-6 mb-12 md:mt-8">
        <PageHeader title={t("home.title")} />
        <UnreachableBanner />
        <LastKnown />
      </PageColumn>
    )
  const Body = all ? ProjectsFirst : ProblemsFirst
  return (
    <PageColumn gap="lg" className="mt-6 mb-12 md:mt-8">
      <PageHeader
        title={t("home.title")}
        actions={
          projects.data ? (
            <NewProjectButton
              canCreate={projects.data.canCreate}
              taken={projects.data.items.map((p) => p.name)}
            />
          ) : undefined
        }
      >
        <StateLine
          adopted={adopted}
          pending={projects.isPending || problems.pending}
          failed={projects.isError}
          problems={problems}
        />
      </PageHeader>
      {projects.isPending ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : projects.isError ? (
        <ProjectsUnread error={projects.error} />
      ) : (
        <Body items={items} adopted={adopted} problems={problems} />
      )}
    </PageColumn>
  )
}

interface BodyProps {
  items: ProjectItem[]
  adopted: ProjectItem[]
  problems: Problems
}

/** Direction A: what needs a person, then the projects opened last, then the machines. */
function ProblemsFirst({ items, adopted, problems }: BodyProps) {
  const t = useT()
  const opened = openedProjects.useValue()
  const place = (p: ProjectItem) => {
    const at = opened.indexOf(p.name)
    return at < 0 ? opened.length : at
  }
  const shown = adopted
    .toSorted((a, b) => place(a) - place(b) || byProjectHealth(a, b))
    .slice(0, PROJECTS_SHOWN)
  return (
    <>
      <ProblemsSection problems={problems} adopted={adopted} />
      <RollingSection problems={problems} adopted={adopted} />
      {adopted.length === 0 ? (
        <Offered items={items} />
      ) : (
        <section aria-labelledby="home-projects" className="flex flex-col gap-3">
          <ProjectsHeader total={adopted.length} />
          <ProjectCells projects={shown} label={t("shell.projects")} />
        </section>
      )}
      <ClusterSection notices={problems.notices} />
      <WarningsSection adopted={adopted} />
    </>
  )
}

const PROJECTS_LISTED = 20

/** Direction B: every project with its own problems under it, and the cluster beside them. */
function ProjectsFirst({ items, adopted, problems }: BodyProps) {
  const t = useT()
  const shared = problems.list.filter((p) => !p.project)
  const shown = adopted.toSorted(byProjectHealth).slice(0, PROJECTS_LISTED)
  return (
    <div className="@container">
      <div className="overview-columns">
        <div className="flex min-w-0 flex-col gap-8">
          <ProblemsSection problems={{ ...problems, list: shared }} adopted={adopted} />
          {adopted.length === 0 ? (
            <Offered items={items} />
          ) : (
            <section aria-labelledby="home-projects" className="@container flex flex-col gap-3">
              <ProjectsHeader total={adopted.length} />
              <Sheet>
                <ul aria-label={t("shell.projects")} className="divide-y divide-v2-border">
                  {shown.map((project) => (
                    <SeenProject key={project.name} project={project} list>
                      {projectProblems(problems.list, project.name)}
                    </SeenProject>
                  ))}
                </ul>
              </Sheet>
            </section>
          )}
        </div>
        <div className="flex min-w-0 flex-col gap-8">
          <ClusterSection notices={problems.notices} />
          <RollingSection problems={problems} adopted={adopted} />
          <WarningsSection adopted={adopted} />
        </div>
      </div>
    </div>
  )
}

function projectProblems(list: ListedProblem[], project: string) {
  const problems = list.filter((p) => p.project === project)
  if (problems.length === 0) return null
  return (
    <ul className="pb-2 pl-6.5">
      {problems.map((problem) =>
        problem.service ? (
          <li key={problem.key}>
            <ProblemEntry project={problem.project ?? ""} service={problem.service} />
          </li>
        ) : null,
      )}
    </ul>
  )
}

function ProjectsHeader({ total }: { total: number }) {
  const t = useT()
  return (
    <SectionHeader
      id="home-projects"
      title={t("shell.projects")}
      count={total}
      action={
        <Link to="/projects" className="type-body text-secondary hover:text-main hover:underline">
          {t("home.allProjects")}
        </Link>
      }
    />
  )
}

function ProjectsUnread({ error }: { error: Error }) {
  const t = useT()
  if (!isStatus(error, 403)) return <Problem error={error} />
  return (
    <Forbidden
      error={error}
      what={t("cluster.whatProjects")}
      missing={[{ group: "", resources: ["namespaces"] }]}
      role="overview"
    />
  )
}

/** While the cluster does not answer: the projects as this browser last saw them, greyed. */
function LastKnown() {
  const t = useT()
  const known = lastKnown()
  const projects = known.projects ?? []
  if (projects.length === 0) return null
  return (
    <section aria-labelledby="home-projects" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h2 id="home-projects" className="type-heading">
          {t("shell.projects")}
        </h2>
        <span className="type-meta text-secondary">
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
        <ProjectCells projects={projects} label={t("shell.projects")} offline />
      </div>
    </section>
  )
}

interface Found {
  project: string
  service: Service
}

interface ListedProblem {
  key: string
  health: Health
  /** The project whose service it is; absent for a cause in the cluster. */
  project?: string
  incident?: IncidentGroup
  item?: ClusterItem
  service?: Service
}

interface Problems {
  /** Still reading the documents of the projects in trouble. */
  pending: boolean
  /** Cluster warnings that take nothing down yet: a count and a link. */
  notices: number
  /** Every problem once, worst first; a cause in the cluster leads the services it reaches. */
  list: ListedProblem[]
  rolling: Found[]
  /** Projects in trouble whose document could not be read: their problems are not listed. */
  unchecked: number
  /** The cluster-wide causes could not all be read. */
  incidentsUnchecked: boolean
}

/** Every problem once: a cause in the cluster shows once, with the services it takes down. */
function useProblems(adopted: ProjectItem[]): Problems {
  const attention = useAttention()
  const incidentList = useQuery(clusterIncidentsQuery)
  const incidents = incidentList.data?.items ?? []
  const { found, pending, unchecked } = useTroubledServices(adopted)
  const { broken, rolling } = serviceProblems(found, takenDown(incidents))
  const { nodes, notices } = clusterProblems(attention.items, incidents)
  const list = [
    ...groupIncidents(incidents).map((incident): ListedProblem => ({
      key: incident.key,
      health: "fail",
      incident,
    })),
    ...nodes.map((item): ListedProblem => ({ key: item.key, health: item.health, item })),
    ...broken.map(({ project, service }): ListedProblem => ({
      key: `${project}/${service.id}`,
      health: statusOf(service).health,
      project,
      service,
    })),
  ].toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  return {
    pending: pending || incidentList.isPending || attention.pending,
    notices,
    list,
    rolling,
    unchecked,
    incidentsUnchecked:
      (incidentList.data?.errors.length ?? 0) > 0 ||
      (incidentList.isError && !isUnreachable(incidentList.error)),
  }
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

function serviceProblems(found: Found[], down: ReturnType<typeof takenDown>) {
  const reached = ({ project, service }: Found) =>
    isTakenDown(down, project, service) || service.diagnoses?.some((d) => d.incident)
  const rolling = found.filter((f) => statusOf(f.service).health === "progress")
  const broken = found.filter((f) => {
    const status = statusOf(f.service)
    return status.health !== "progress" && needsAttention(status) && !reached(f)
  })
  return { broken: broken.toSorted(byFound), rolling: rolling.toSorted(byFound) }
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
  // The page says why the list could not be read.
  if (failed) return null
  const { text, health } = homeState(t, adopted, problems)
  const rolling = problems.rolling.length
  return (
    <section aria-label={t("home.status")}>
      {pending ? (
        <Skeleton className="h-(--type-body-leading) w-72 max-w-full" />
      ) : (
        <PageState
          health={health}
          sentence={t("common.sentences", [
            text,
            rolling ? t("home.state.rolling", rolling) : undefined,
          ])}
        />
      )}
    </section>
  )
}

function homeState(
  t: ReturnType<typeof useT>,
  adopted: ProjectItem[],
  { list, rolling, unchecked }: Problems,
): { text?: string; health: Health } {
  const [first] = list
  if (first) {
    const only = list.length === 1 ? first.item : undefined
    return {
      text: only ? t("home.state.node", only.text) : t("home.state.problems", list.length),
      health: first.health,
    }
  }
  if (unchecked > 0) return { text: t("home.state.unchecked", unchecked), health: "warn" }
  if (adopted.length === 0) return { text: t("home.state.empty"), health: "idle" }
  if (rolling.length > 0) return { health: "progress" }
  const services = adopted.reduce((n, p) => n + (p.health?.services ?? 0), 0)
  return { text: t("home.state.fine", services, adopted.length), health: "ok" }
}

const titleOf = (projects: ProjectItem[], name: string) =>
  projectTitle(
    projects.find((p) => p.name === name),
    name,
  )

function ProblemsSection({ problems, adopted }: { problems: Problems; adopted: ProjectItem[] }) {
  const t = useT()
  if (problems.pending) return null
  if (problems.list.length === 0) return <Unchecked problems={problems} />
  return (
    <Section id="home-problems" title={t("attention.title")} count={problems.list.length}>
      <FoldedRows items={problems.list} limit={PROBLEMS_SHOWN} keyOf={(p) => p.key}>
        {({ incident, item, service, project = "" }) =>
          incident ? (
            <IncidentEntry group={incident} />
          ) : item ? (
            <AttentionEntry item={item} />
          ) : service ? (
            <ProblemEntry project={project} title={titleOf(adopted, project)} service={service} />
          ) : null
        }
      </FoldedRows>
      <Unchecked problems={problems} inset />
    </Section>
  )
}

function RollingSection({ problems, adopted }: { problems: Problems; adopted: ProjectItem[] }) {
  const t = useT()
  if (problems.pending || problems.rolling.length === 0) return null
  return (
    <Section id="home-progress" title={t("home.inProgress")} count={problems.rolling.length}>
      <FoldedRows items={problems.rolling} limit={ROLLING_SHOWN} keyOf={(f) => f.service.id}>
        {({ project, service }) => (
          <RollingRow project={project} title={titleOf(adopted, project)} service={service} />
        )}
      </FoldedRows>
    </Section>
  )
}

function RollingRow({ project, title, service }: Found & { title: string }) {
  const t = useT()
  const word = useStatusWord()
  const status = statusOf(service)
  return (
    <div className="relative flex min-h-11 flex-wrap items-center gap-x-3 gap-y-0.5 px-5 py-2.5 hover:bg-v2-surface-hover">
      <StatusDot health={status.health} />
      <Link
        {...serviceLink(project, service)}
        className="min-w-0 truncate text-sm font-medium text-main after:absolute after:inset-0"
        translate="no"
      >
        {service.name}
      </Link>
      <span className="min-w-0 truncate type-meta text-secondary" translate="no">
        {title}
      </span>
      <span className="ml-auto type-meta whitespace-nowrap text-secondary">
        {status.desired === undefined
          ? word(status)
          : t("attention.ready", status.ready ?? 0, status.desired)}
      </span>
    </div>
  )
}

/** The machines under the projects: how full they are, and what the cluster page lists. */
function ClusterSection({ notices }: { notices: number }) {
  const t = useT()
  const cluster = useQuery(clusterQuery).data
  const nodes = useQuery(nodesQuery).data
  const badge = useUpgradeBadge(useQuery(upgradesQuery).data)
  if (!nodes || nodes.items.length === 0) return null
  const ready = readyNodes(nodes.items)
  return (
    <section aria-labelledby="home-cluster" className="flex min-w-0 flex-col gap-3">
      <SectionHeader
        id="home-cluster"
        title={t("shell.cluster")}
        action={
          <Link to="/cluster" className="type-body text-secondary hover:text-main hover:underline">
            {t("home.openCluster")}
          </Link>
        }
      />
      <Sheet>
        <div className="flex min-h-11 flex-wrap items-center gap-x-3 gap-y-1 px-5 py-2.5 type-meta text-secondary">
          <span className="flex items-center gap-2 type-body font-medium text-main">
            <StatusDot health={ready === nodes.items.length ? "ok" : "fail"} />
            {t("home.nodesReady", ready, nodes.items.length)}
          </span>
          {cluster?.name ? <span translate="no">{cluster.name}</span> : null}
          <span translate="no">{kubernetesVersion(cluster)}</span>
          {badge ? <span>{badge.text}</span> : null}
        </div>
        <div className="flex flex-wrap gap-x-8 gap-y-4 px-5 py-4 *:flex-1 *:basis-44">
          <ClusterTotals data={nodes} />
        </div>
        {notices > 0 ? <Notices count={notices} /> : null}
      </Sheet>
    </section>
  )
}

function kubernetesVersion(cluster?: Schemas.Cluster) {
  const version = cluster?.kubernetesVersion.split("+")[0]
  return version && [cluster?.distribution, version].filter(Boolean).join(" ")
}

/** What Home could not check, so a quiet page is not read as a healthy one. */
function Unchecked({ problems, inset }: { problems: Problems; inset?: boolean }) {
  const t = useT()
  if (problems.unchecked === 0 && !problems.incidentsUnchecked) return null
  return (
    <ul className={cn("flex flex-col gap-1 type-meta text-secondary", inset && "px-5 py-3")}>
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
    <p className="flex flex-wrap items-center gap-2 px-5 py-3 type-meta text-secondary">
      <StatusDot health="warn" />
      {t("home.clusterNotices", count)}
      <Link to="/cluster" className="text-foreground hover:underline">
        {t("shell.cluster")}
      </Link>
    </p>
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
        <span className="type-meta text-secondary">{t("cluster.noProjectsBody")}</span>
      </div>
      <OtherNamespaces namespaces={otherNamespaces(items, false)} limit={OFFERED} />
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

/** The last hour's warnings, folded: most pass by themselves. Nothing when there are none. */
function WarningsSection({ adopted }: { adopted: ProjectItem[] }) {
  const t = useT()
  const warnings = useQuery(recentWarningsQuery)
  if (warnings.isPending || (warnings.isError && isStatus(warnings.error, 403))) return null
  if (warnings.isError) return <Problem error={warnings.error} what={t("cluster.warnings")} />
  const folded = fold(warnings.data.items)
  if (folded.length === 0) return null
  return <WarningList folded={folded} adopted={adopted} />
}

function WarningList({ folded, adopted }: { folded: Folded[]; adopted: ProjectItem[] }) {
  const t = useT()
  const services = new Map(
    adopted.flatMap((p) => (p.services ?? []).map((s) => [`${p.name}/${s.kind}/${s.name}`, s])),
  )
  return (
    <Collapsible>
      <section aria-labelledby="home-warnings" className="flex flex-col gap-3">
        <h2 id="home-warnings">
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("cluster.warnings")}
            <span className="type-meta text-tertiary tabular-nums">{folded.length}</span>
          </CollapsibleTrigger>
        </h2>
        <CollapsibleContent>
          <Sheet>
            <ul className="divide-y divide-v2-border">
              {folded.slice(0, WARNINGS_SHOWN).map((row) => (
                <WarningRow key={row.key} row={row} services={services} />
              ))}
            </ul>
            {folded.length > WARNINGS_SHOWN ? (
              <Link
                to="/cluster"
                hash="cluster-warnings"
                className="flex h-11 items-center px-5 focus-inset type-body text-secondary hover:bg-v2-surface-hover hover:text-main"
              >
                {t("home.allWarnings", folded.length)}
              </Link>
            ) : null}
          </Sheet>
        </CollapsibleContent>
      </section>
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
    <li className="flex flex-wrap items-baseline gap-x-4 gap-y-0.5 px-5 py-2.5 md:grid md:grid-cols-warning">
      <WarningTarget row={row} services={services} />
      <span className="min-w-0 truncate" title={row.event.note}>
        <span className="font-semibold" translate="no">
          {row.event.reason}
        </span>
        {row.count > 1 ? <span className="type-meta text-secondary"> ×{row.count}</span> : null}
        {row.event.note ? <span className="text-secondary"> {row.event.note}</span> : null}
      </span>
      <Ago iso={row.event.lastSeenAt} className="type-meta text-secondary" />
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
        <span className="shrink-0 whitespace-nowrap type-meta text-secondary" translate="no">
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
        className="max-w-1/2 min-w-0 truncate type-meta text-secondary hover:text-foreground hover:underline"
        translate="no"
        title={namespace}
      >
        {namespace}
      </Link>
      <span aria-hidden="true" className="shrink-0 type-meta text-secondary">
        /
      </span>
    </>
  )
}
