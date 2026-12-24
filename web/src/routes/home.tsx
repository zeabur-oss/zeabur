import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useState } from "react"

import { isStatus, type Schemas } from "@/api/client"
import { clusterProblemsQuery, nodesQuery, projectsQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { useVerdicts } from "@/components/browser-check"
import { LoadingRows } from "@/components/page"
import { NewProjectButton } from "@/components/new-project"
import { Problem } from "@/components/problem"
import { FoldedRows, PageState, Sheet } from "@/components/section"
import { ClusterProblem, ProblemsUnchecked } from "@/components/cluster-problem"
import { ServiceProblem } from "@/components/problem-row"
import { StatusDot } from "@/components/status"
import { UnreachableBanner, useReachability } from "@/components/unreachable"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { useT } from "@/i18n"
import { lastKnown, rememberKnown } from "@/lib/last-known"
import { loadedValue } from "@/lib/status"
import { cn } from "@/lib/utils"
import {
  compareProjects,
  mayAdoptNone,
  otherNamespaces,
  projectTitle,
  readable,
  servicesIn,
} from "@/model/project"
import { healthRank, type Health } from "@/model/service"
import { ProjectCards, RECENT, useProjectsUsage } from "@/components/project-card"
import { AttentionEntry, type ClusterItem } from "@/routes/cluster/attention"
import { Forbidden } from "@/routes/cluster/forbidden"
import { useNotices } from "@/routes/home-notices"
import { byRoom, HomeServers, SERVERS_SHOWN } from "@/routes/home-servers"
import { OtherNamespaces } from "@/routes/projects"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

type ProjectItem = Schemas.ProjectSummary

const PROBLEMS_SHOWN = 4

/** The projects that changed last. */
const recentOf = (projects: readonly ProjectItem[]) =>
  projects.toSorted((a, b) => compareProjects(a, b, "changed")).slice(0, RECENT)

/** Namespaces offered for adoption on an empty Home. */
const OFFERED = 5

export function HomePage() {
  const t = useT()
  const reach = useReachability()
  const projects = useQuery({ ...projectsQuery, refetchOnWindowFocus: "always" })
  const nodes = useQuery(nodesQuery)
  const items = readable(projects.data?.items ?? [])
  const adopted = items.filter((p) => p.adopted)
  const problems = useProblems()
  const reading = useFirstRead(projects.isPending || problems.pending)
  useEffect(() => {
    if (projects.data)
      rememberKnown({
        projects: recentOf(readable(projects.data.items).filter((p) => p.adopted)),
      })
  }, [projects.data])
  useEffect(() => {
    if (nodes.data) rememberKnown({ servers: byRoom(nodes.data.items).slice(0, SERVERS_SHOWN) })
  }, [nodes.data])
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
      <PageHeader title={t("home.title")}>
        <StateLine
          adopted={adopted}
          pending={reading}
          failed={projects.isError}
          problems={problems}
        />
      </PageHeader>
      {projects.isError ? (
        <ProjectsUnread error={projects.error} />
      ) : reading || !projects.data ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : (
        <>
          <ProblemsSection problems={problems} adopted={adopted} />
          {adopted.length === 0 ? (
            <>
              <FirstProject items={projects.data.items} canCreate={projects.data.canCreate} />
              <Offered items={items} />
            </>
          ) : (
            <RecentProjects projects={adopted} />
          )}
          <HomeServers nodes={nodes.data?.items ?? []} />
        </>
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

function RecentProjects({ projects }: { projects: ProjectItem[] }) {
  const t = useT()
  const { usage } = useProjectsUsage()
  return (
    <section aria-labelledby="home-projects" className="flex flex-col gap-3">
      <SectionHeader
        id="home-projects"
        title={t("home.recent")}
        action={
          <Link to="/projects" className="type-body text-secondary hover:text-main hover:underline">
            {t("home.allProjects", projects.length)}
          </Link>
        }
      />
      <ProjectCards projects={recentOf(projects)} label={t("home.recent")} usage={usage} recent />
    </section>
  )
}

/** No project yet: make one. */
function FirstProject({
  items,
  canCreate,
}: {
  items: ProjectItem[]
  canCreate: Schemas.AccessReview
}) {
  const t = useT()
  const denied = canCreate.denied === true
  return (
    <Empty>
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="projects" />
        </EmptyMedia>
        <EmptyTitle>{t(denied ? "cluster.noProjects" : "home.firstProject")}</EmptyTitle>
        <EmptyDescription>
          {t(denied ? "projects.noneDenied" : "home.firstProject.body")}
        </EmptyDescription>
      </EmptyHeader>
      <EmptyContent className="flex-row flex-wrap justify-center">
        <NewProjectButton canCreate={canCreate} taken={items.map((p) => p.name)} />
      </EmptyContent>
    </Empty>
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

/** While the cluster does not answer: the projects and servers as this browser last saw them,
 * greyed. */
function LastKnown() {
  const t = useT()
  const { projects = [], servers = [], at } = lastKnown()
  if (projects.length === 0 && servers.length === 0) return null
  return (
    <>
      <p className="type-body text-secondary">
        {t("home.lastKnown")}
        {at ? (
          <>
            {t("common.sep")}
            <Ago iso={new Date(at).toISOString()} />
          </>
        ) : null}
      </p>
      <div className="flex flex-col gap-8 opacity-60 grayscale">
        {projects.length > 0 ? (
          <section aria-labelledby="home-projects" className="flex flex-col gap-3">
            <SectionHeader id="home-projects" title={t("home.recent")} />
            <ProjectCards projects={projects} label={t("home.recent")} recent />
          </section>
        ) : null}
        <HomeServers nodes={servers} />
      </div>
    </>
  )
}

/** A problem of the server's list, or a notice of the cluster. */
type Row = { key: string; health: Health } & (
  | { problem: Schemas.ListedProblem }
  | { item: ClusterItem }
)

interface Problems {
  /** Still reading what the list is made of. */
  pending: boolean
  /** What needs a person: what stops a service first, in the server's order, then the rest. */
  list: Row[]
  /** How many of them stop a service. */
  stopping: number
  /** Projects that could not be read, or not all of them: their problems are not listed. */
  unchecked: number
  /** Something could not be checked, apart from what the person may not read. */
  partial: boolean
}

function useProblems(): Problems {
  const notices = useNotices()
  const problems = useQuery(clusterProblemsQuery)
  const found = problems.data?.items ?? []
  const verdict = useVerdicts(
    found.map((p) => p.diagnosis),
    problems.dataUpdatedAt,
  )
  const listed = found
    .filter((p) => verdict(p.diagnosis) === "problem")
    .map((problem): Row => ({ key: problem.id, health: problem.diagnosis.severity, problem }))
  const stopping = listed.filter((row) => row.health === "fail")
  const others = [
    ...listed.filter((row) => row.health !== "fail"),
    ...notices.items.map((item): Row => ({ key: item.key, health: item.health, item })),
  ].toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  return {
    pending:
      problems.isPending ||
      notices.pending ||
      found.some((p) => verdict(p.diagnosis) === "checking"),
    list: [...stopping, ...others],
    stopping: stopping.length,
    unchecked: problems.data?.unchecked?.length ?? 0,
    partial:
      problems.isError ||
      notices.partial ||
      (problems.data?.errors.some((error) => error.code !== 403) ?? false),
  }
}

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
  return (
    <section aria-label={t("home.status")}>
      {pending ? (
        <Skeleton className="h-(--type-body-leading) w-72 max-w-full" />
      ) : (
        <PageState health={health} sentence={text} />
      )}
    </section>
  )
}

function homeState(
  t: ReturnType<typeof useT>,
  adopted: ProjectItem[],
  { list, stopping, unchecked, partial }: Problems,
): { text: string; health: Health } {
  if (list.length > 0)
    return {
      text: t("home.state.problems", stopping, list.length - stopping),
      health: stopping > 0 ? "fail" : "warn",
    }
  if (unchecked > 0) return { text: t("home.state.unchecked", unchecked), health: "warn" }
  if (partial) return { text: t("problems.unchecked"), health: "warn" }
  if (adopted.length === 0) return { text: t("home.state.empty"), health: "idle" }
  const services = adopted.flatMap(servicesIn)
  const rolling = services.filter((service) => service.health === "progress").length
  if (rolling > 0) return { text: t("home.state.rolling", rolling), health: "progress" }
  const running = adopted.reduce((n, p) => n + (loadedValue(p.workloads)?.health.services ?? 0), 0)
  return { text: t("home.state.fine", running, adopted.length), health: "ok" }
}

const titleOf = (projects: ProjectItem[], name: string) =>
  projectTitle(
    projects.find((p) => p.name === name),
    name,
  )

/** The line under the title is this list's heading. */
function ProblemsSection({ problems, adopted }: { problems: Problems; adopted: ProjectItem[] }) {
  const t = useT()
  if (problems.list.length === 0) return <Unchecked problems={problems} />
  return (
    <section aria-label={t("attention.title")}>
      <Sheet>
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
      </Sheet>
    </section>
  )
}

/** What Home could not check, so a quiet page is not read as a healthy one. */
function Unchecked({ problems, inset }: { problems: Problems; inset?: boolean }) {
  const t = useT()
  // Without any problem, the line under the title says it.
  const partial = problems.partial && (problems.list.length > 0 || problems.unchecked > 0)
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
