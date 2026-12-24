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
import { FoldedRows, PageState, Section, Sheet } from "@/components/section"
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
import { cn } from "@/lib/utils"
import {
  compareProjects,
  mayAdoptNone,
  otherNamespaces,
  projectTitle,
  readable,
} from "@/model/project"
import { failedReads, homeRows, homeState, uncheckedNotes } from "@/model/home"
import type { HomeFacts, HomeRow } from "@/model/home"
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

const adoptedIn = (list: Schemas.ProjectList) => readable(list.items).filter((p) => p.adopted)

/** The projects that changed last. */
const recentOf = (projects: readonly ProjectItem[]) =>
  projects.toSorted((a, b) => compareProjects(a, b, "changed")).slice(0, RECENT)

/** Namespaces offered for adoption on an empty Home. */
const OFFERED = 5

export function HomePage() {
  const t = useT()
  const reach = useReachability()
  useRemembered()
  return (
    <PageColumn gap="lg" className="mt-6 mb-12 md:mt-8">
      {reach.down ? (
        <>
          <PageHeader title={t("home.title")} />
          <UnreachableBanner />
          <LastKnown />
        </>
      ) : (
        <Answers />
      )}
    </PageColumn>
  )
}

/** Keeps what the page shows while the cluster does not answer. */
function useRemembered() {
  const projects = useQuery(projectsQuery).data
  const nodes = useQuery(nodesQuery).data
  useEffect(() => {
    if (projects) rememberKnown({ projects: recentOf(adoptedIn(projects)) })
  }, [projects])
  useEffect(() => {
    if (nodes) rememberKnown({ servers: byRoom(nodes.items).slice(0, SERVERS_SHOWN) })
  }, [nodes])
}

/** What is wrong, what changed, and whether there is room. */
function Answers() {
  const t = useT()
  const projects = useQuery({ ...projectsQuery, refetchOnWindowFocus: "always" })
  const adopted = projects.data ? adoptedIn(projects.data) : []
  const problems = useProblems()
  const reading = useFirstRead(projects.isPending || problems.pending)
  return (
    <>
      <PageHeader title={t("home.title")}>
        {/* The page says why the list could not be read. */}
        {projects.isError ? null : (
          <StateLine adopted={adopted} pending={reading} problems={problems} />
        )}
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
              <FirstProject list={projects.data} />
              <Offered items={readable(projects.data.items)} />
            </>
          ) : (
            <RecentProjects projects={adopted} />
          )}
          <Servers />
        </>
      )}
    </>
  )
}

function Servers() {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  // Who may not read the servers has nothing to do with them; any other failure is said.
  if (nodes.error && !nodes.data && !isStatus(nodes.error, 403))
    return (
      <Section id="home-servers" title={t("cluster.nodes")}>
        <Problem error={nodes.error} />
      </Section>
    )
  return <HomeServers nodes={nodes.data?.items ?? []} />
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
function FirstProject({ list: { items, canCreate } }: { list: Schemas.ProjectList }) {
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

interface Problems extends HomeFacts {
  /** Still reading what the list is made of. */
  pending: boolean
  /** What needs a person, those that stop a service first. */
  list: HomeRow<ClusterItem>[]
}

function useProblems(): Problems {
  const notices = useNotices()
  const read = useServerProblems()
  const { list, stopping } = homeRows(read.items, notices.items)
  return {
    pending: read.pending || notices.pending,
    list,
    stopping,
    others: list.length - stopping,
    unchecked: read.unchecked,
    partial: read.partial || notices.partial,
  }
}

/** The server's list, without the domains this browser reaches. */
function useServerProblems() {
  const { data, dataUpdatedAt, isPending, isError } = useQuery(clusterProblemsQuery)
  const found = data?.items ?? []
  const verdict = useVerdicts(
    found.map((p) => p.diagnosis),
    dataUpdatedAt,
  )
  return {
    items: found.filter((p) => verdict(p.diagnosis) === "problem"),
    pending: isPending || found.some((p) => verdict(p.diagnosis) === "checking"),
    unchecked: data?.unchecked?.length ?? 0,
    partial: isError || failedReads(data?.errors),
  }
}

function StateLine({
  adopted,
  pending,
  problems,
}: {
  adopted: ProjectItem[]
  pending: boolean
  problems: Problems
}) {
  const t = useT()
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
  const { projects, partial } = uncheckedNotes(problems)
  if (projects === 0 && !partial) return null
  return (
    <ul className={cn("flex flex-col gap-1 type-meta text-secondary", inset && "px-5 py-3")}>
      {projects > 0 ? (
        <li className="flex items-center gap-2">
          <StatusDot health="idle" />
          {t("home.unchecked", projects)}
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
