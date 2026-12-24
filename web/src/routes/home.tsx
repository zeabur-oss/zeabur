import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useState } from "react"

import { isStatus, type Schemas } from "@/api/client"
import {
  CLUSTER_POLL,
  clusterProblemsQuery,
  clusterQuery,
  nodesQuery,
  projectsQuery,
  upgradesQuery,
} from "@/api/queries"
import { Ago } from "@/components/bits"
import { useVerdicts } from "@/components/browser-check"
import { LoadingRows } from "@/components/page"
import { NewProjectButton } from "@/components/new-project"
import { Problem } from "@/components/problem"
import { FoldedRows, PageState, Section, Sheet } from "@/components/section"
import { ClusterProblem, ProblemsUnchecked } from "@/components/cluster-problem"
import { ServiceProblem } from "@/components/problem-row"
import { StatusDot } from "@/components/status"
import { UnreachableBanner, useReachability } from "@/components/unreachable"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { useT, writeSentence } from "@/i18n"
import { lastKnown, rememberKnown } from "@/lib/last-known"
import { serviceLink } from "@/lib/place"
import { loadedValue } from "@/lib/status"
import { openedProjects } from "@/lib/stores"
import { cn } from "@/lib/utils"
import {
  mayAdoptNone,
  otherNamespaces,
  projectRank,
  projectTitle,
  readable,
  servicesIn,
} from "@/model/project"
import { healthRank, type Health } from "@/model/service"
import { ProjectCells } from "@/components/project-card"
import { AttentionEntry, useAttention, type ClusterItem } from "@/routes/cluster/attention"
import { Forbidden } from "@/routes/cluster/forbidden"
import { useUpgradeBadge } from "@/routes/cluster/upgrade"
import { OtherNamespaces } from "@/routes/projects"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { ClusterTotals, readyNodes } from "@/routes/cluster/totals"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

type ProjectItem = Schemas.ProjectSummary

const PROJECTS_SHOWN = 6
const PROBLEMS_SHOWN = 5
const ROLLING_SHOWN = 3
/** Namespaces offered for adoption on an empty Home. */
const OFFERED = 5

export function HomePage() {
  const t = useT()
  const reach = useReachability()
  const projects = useQuery({ ...projectsQuery, refetchInterval: CLUSTER_POLL })
  const items = readable(projects.data?.items ?? [])
  const adopted = items.filter((p) => p.adopted)
  const problems = useProblems(adopted)
  const reading = useFirstRead(projects.isPending || problems.pending)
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
          pending={reading}
          failed={projects.isError}
          problems={problems}
        />
      </PageHeader>
      {projects.isError ? (
        <ProjectsUnread error={projects.error} />
      ) : reading ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : (
        <Body items={items} adopted={adopted} problems={problems} />
      )}
    </PageColumn>
  )
}

/** Whether the page still waits for its first complete read. The problems stand above the projects,
 * so nothing shows before they are known; later reads change the page in place. */
function useFirstRead(pending: boolean) {
  const [read, setRead] = useState(!pending)
  if (!read && !pending) setRead(true)
  return !read && pending
}

interface BodyProps {
  items: ProjectItem[]
  adopted: ProjectItem[]
  problems: Problems
}

/** What needs a person, then the projects opened last, then the machines. */
function Body({ items, adopted, problems }: BodyProps) {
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
          <ProjectCells projects={shown} label={t("shell.projects")} brief />
        </section>
      )}
      <ClusterSection notices={problems.notices} />
    </>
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
      missing={[{ group: "", resources: ["namespaces"], verbs: ["list"] }]}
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

interface Rolling {
  project: string
  service: Schemas.ServiceSummary
}

/** A problem of the server's list, or a cluster notice that cannot wait. */
type Row = { key: string; health: Health } & (
  | { problem: Schemas.ListedProblem }
  | { item: ClusterItem }
)

interface Problems {
  /** Still reading what the list is made of. */
  pending: boolean
  /** Cluster notices that break nothing: a count and a link. */
  notices: number
  /** What needs a person, worst first. */
  list: Row[]
  rolling: Rolling[]
  /** Projects that could not be read, or not all of them: their problems are not listed. */
  unchecked: number
  /** Some of the cluster could not be read. */
  partial: boolean
  /** The last read of the list failed: what shows is from an earlier one, if any. */
  failed: boolean
}

function useProblems(adopted: ProjectItem[]): Problems {
  const { items } = useAttention()
  const nodes = useQuery(nodesQuery)
  const problems = useQuery(clusterProblemsQuery)
  const found = problems.data?.items ?? []
  const verdict = useVerdicts(
    found.map((p) => p.diagnosis),
    problems.dataUpdatedAt,
  )
  const open = items.filter((i) => i.health === "fail" || i.health === "warn")
  const lifted = open.filter((i) => i.lift)
  const list = [
    ...lifted.map((item): Row => ({ key: item.key, health: item.health, item })),
    ...found
      .filter((p) => verdict(p.diagnosis) === "problem")
      .map((problem): Row => ({ key: problem.id, health: problem.diagnosis.severity, problem })),
  ].toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  return {
    pending:
      problems.isPending ||
      nodes.isPending ||
      found.some((p) => verdict(p.diagnosis) === "checking"),
    notices: open.length - lifted.length,
    list,
    rolling: rollingIn(adopted),
    unchecked: problems.data?.unchecked?.length ?? 0,
    partial: (problems.data?.errors.length ?? 0) > 0 || problems.isError,
    failed: problems.isError,
  }
}

const rollingIn = (projects: ProjectItem[]): Rolling[] =>
  projects.flatMap((p) =>
    servicesIn(p)
      .filter((service) => service.health === "progress")
      .map((service) => ({ project: p.name, service })),
  )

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
  { list, rolling, unchecked, failed }: Problems,
): { text?: string; health: Health } {
  const [first] = list
  if (first) {
    return { text: rowState(t, list), health: first.health }
  }
  if (failed) return { text: t("problems.unchecked"), health: "warn" }
  if (unchecked > 0) return { text: t("home.state.unchecked", unchecked), health: "warn" }
  if (adopted.length === 0) return { text: t("home.state.empty"), health: "idle" }
  if (rolling.length > 0) return { health: "progress" }
  const services = adopted.reduce((n, p) => n + (loadedValue(p.workloads)?.health.services ?? 0), 0)
  return { text: t("home.state.fine", services, adopted.length), health: "ok" }
}

/** One problem of the cluster says itself; several, or a service's, are counted. */
function rowState(t: ReturnType<typeof useT>, list: Row[]) {
  const [only, ...more] = list
  if (only && more.length === 0) {
    if ("item" in only) return t("home.state.node", only.item.text)
    if (!only.problem.project) return writeSentence(t, only.problem.diagnosis.cause)
  }
  return t("home.state.problems", list.length)
}

const titleOf = (projects: ProjectItem[], name: string) =>
  projectTitle(
    projects.find((p) => p.name === name),
    name,
  )

function ProblemsSection({ problems, adopted }: { problems: Problems; adopted: ProjectItem[] }) {
  const t = useT()
  if (problems.list.length === 0) return <Unchecked problems={problems} />
  return (
    <Section id="home-problems" title={t("attention.title")} count={problems.list.length}>
      <FoldedRows items={problems.list} limit={PROBLEMS_SHOWN} keyOf={(p) => p.key}>
        {(row) =>
          "item" in row ? (
            <AttentionEntry item={row.item} />
          ) : row.problem.project ? (
            <ServiceProblem problem={row.problem} title={titleOf(adopted, row.problem.project)} />
          ) : (
            <ClusterProblem problem={row.problem} on="home" />
          )
        }
      </FoldedRows>
      <Unchecked problems={problems} inset />
    </Section>
  )
}

function RollingSection({ problems, adopted }: { problems: Problems; adopted: ProjectItem[] }) {
  const t = useT()
  if (problems.rolling.length === 0) return null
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

function RollingRow({ project, title, service }: Rolling & { title: string }) {
  const t = useT()
  return (
    <div className="relative flex min-h-11 flex-wrap items-center gap-x-3 gap-y-0.5 px-5 py-2.5 hover:bg-v2-surface-hover">
      <StatusDot health={service.health} />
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
        {service.desired == null
          ? t("status.rollingOut")
          : t("attention.ready", service.ready ?? 0, service.desired)}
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
  // Without any problem, the line under the title says that the read failed.
  const partial = problems.partial && !(problems.failed && problems.list.length === 0)
  if (problems.unchecked === 0 && !partial) return null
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
      {partial ? (
        <li>
          <ProblemsUnchecked />
        </li>
      ) : null}
    </ul>
  )
}

function Notices({ count }: { count: number }) {
  const t = useT()
  return (
    <Link
      to="/cluster"
      className="flex min-h-11 items-center gap-2 px-5 py-2.5 focus-inset type-meta text-secondary hover:bg-v2-surface-hover hover:text-main"
    >
      <StatusDot health="warn" />
      {t("home.clusterNotices", count)}
    </Link>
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
