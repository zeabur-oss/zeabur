import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useEffect, useRef, useState } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ListBulletsIcon from "~icons/ph/list-bullets"
import LightbulbIcon from "~icons/ph/lightbulb"
import TreeStructureIcon from "~icons/ph/tree-structure"

import { isUnreachable, type Schemas } from "@/api/client"
import { projectGapsQuery, projectProblemsQuery, projectQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import {
  CoverageState,
  failingCoverage,
  toolsOf,
  useBackups,
  type Coverage,
} from "@/components/backups"
import { useDatabases } from "@/components/databases"
import { CreateServiceButton } from "@/components/add/menu"
import { Freshness } from "@/components/freshness"
import { ProjectDeleting, useDeletion } from "@/components/project-deleting"
import { GapList } from "@/components/gaps"
import { ClusterProblem, ProblemsUnchecked } from "@/components/cluster-problem"
import { ProblemGroupRow } from "@/routes/project/problem-group"
import { BuildWarning, refusedAmong, RefusedKinds } from "@/components/refused"
import { StatusPill } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardContent, CardHeader, CardTitle } from "@zeabur-oss/design-system/components/card"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { useT } from "@/i18n"
import { useHistoryIndex, useLocationText } from "@/lib/history"
import { PHONE, useMedia, WIDE } from "@/lib/media"
import { useProjectSummary } from "@/lib/project-name"
import { projectView, rememberProject } from "@/lib/stores"
import { mapReadable } from "@/model/layout"
import { suggestionsOf } from "@/model/overview"
import { projectTitle } from "@/model/project"
import { needsAttention, statusOf, type Project, type Service } from "@/model/service"
import { projectHealth } from "@/model/service-rows"
import { mapLayout, ProjectMap } from "@/routes/project/architecture"
import { ProjectData, refusedPlaces, useProjectEvents } from "@/routes/project/data"
import { NextStep } from "@/routes/project/next-step"
import { ServicesTable } from "@/routes/project/services-table"
import { Activity, Resources } from "@/routes/project/side"
import { projectSearch, type ProjectView } from "@/routes/search"

const route = getRouteApi("/projects/$project")

/** Groups Needs attention lists before "Show all". */
const PROBLEMS_SHOWN = 5
const PROBLEMS_SHOWN_PHONE = 3

export function ProjectPage() {
  const { project } = route.useParams()
  useEffect(() => rememberProject(project), [project])
  const deleting = useDeletion(project)
  if (deleting) return <ProjectDeleting key={project} project={project} />
  return (
    <div className="flex min-h-full flex-1 flex-col">
      <ProjectData project={project}>
        {(data, unreadable) => (
          <ProjectBody project={project} data={data} unreadable={unreadable} />
        )}
      </ProjectData>
    </div>
  )
}

/** The canvas the map would get on this screen, before it is drawn: beside the activity column it
 * fills the window below the header and the problems; above the activity it keeps its least
 * height (`min-h-140`). */
function mapCanvas(broken: boolean): [number, number] {
  const main = document.querySelector("main")
  const width = main?.clientWidth ?? window.innerWidth
  if (!window.matchMedia(WIDE).matches) return [width, 560]
  return [width - 320, Math.max(560, window.innerHeight - (broken ? 240 : 100))]
}

/**
 * The map when it can be read fitted to the screen, else the list. The view chosen last in this
 * project stands only where the map is readable; `?view` always does. Decided once the databases,
 * which the map also draws, have loaded.
 */
function useView(project: string, data: Project): ProjectView {
  const search = route.useSearch()
  const databases = useDatabases(project)
  const whole = useQuery(projectQuery(project)).data ?? data
  const [decided, setDecided] = useState<ProjectView>()
  const decide = (): ProjectView => {
    if (window.matchMedia(PHONE).matches) return "list"
    const broken = data.services.some((s) => needsAttention(statusOf(s)))
    const laid = mapLayout(data, whole, databases.data?.items ?? [])
    if (!mapReadable(laid, ...mapCanvas(broken))) return "list"
    return projectView.get(project) ?? "map"
  }
  const initial = decided ?? decide()
  if (decided === undefined && !databases.isPending) setDecided(initial)
  return search.view ?? initial
}

function ProjectBody({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  const view = useView(project, data)
  const refused = refusedAmong(unreadable, refusedPlaces.services)
  const databases = useProjectDatabases(project)
  const empty = [data.services, databases, refused].every((list) => list.length === 0)
  return (
    <>
      <Header project={project} data={data} view={empty ? undefined : view} />
      <BuildWarning errors={unreadable} />
      {empty ? (
        <NextStep project={project} />
      ) : view === "map" ? (
        <MapView project={project} data={data} unreadable={unreadable} />
      ) : (
        <ListView project={project} data={data} unreadable={unreadable} />
      )}
    </>
  )
}

function Header({ project, data, view }: { project: string; data: Project; view?: ProjectView }) {
  const t = useT()
  const navigate = route.useNavigate()
  const document = useQuery(projectQuery(project))
  const details = useProjectSummary(project)
  const choose = (next: ProjectView) => {
    projectView.set(project, next)
    void navigate({
      search: (previous) => ({ ...previous, view: next, service: undefined }),
      replace: true,
    })
  }
  return (
    <header className="shrink-0 pt-6 pb-4 md:pt-8">
      <PageColumn>
        <PageHeader
          title={<span translate="no">{projectTitle(details, project)}</span>}
          badges={
            <>
              {details?.displayName ? (
                <span className="type-meta text-muted-foreground" translate="no">
                  {project}
                </span>
              ) : null}
              <HealthPill project={project} data={data} />
            </>
          }
          description={
            details?.description ? (
              <span className="whitespace-pre-line">{details.description}</span>
            ) : undefined
          }
          actions={
            <span className="flex flex-wrap items-center gap-3">
              <Freshness
                project={project}
                updatedAt={document.dataUpdatedAt}
                failed={document.isRefetchError}
              />
              <Suggestions project={project} data={data} />
              {view ? (
                <Segmented
                  label={t("project.view")}
                  value={view}
                  onChange={choose}
                  options={[
                    {
                      value: "map",
                      label: (
                        <>
                          <TreeStructureIcon aria-hidden="true" />
                          {t("project.viewMap")}
                        </>
                      ),
                    },
                    {
                      value: "list",
                      label: (
                        <>
                          <ListBulletsIcon aria-hidden="true" />
                          {t("project.viewList")}
                        </>
                      ),
                    },
                  ]}
                />
              ) : null}
              <CreateServiceButton project={project} />
            </span>
          }
        />
      </PageColumn>
    </header>
  )
}

function useProjectDatabases(project: string) {
  return useDatabases(project).data?.items ?? []
}

function HealthPill({ project, data }: { project: string; data: Project }) {
  const t = useT()
  const health = projectHealth(data.services, useProjectDatabases(project))
  if (health.services === 0) return null
  if (health.worst === "fail")
    return (
      <StatusPill health="fail">
        {health.warning > 0
          ? [
              t("overview.failingCount", health.failing),
              t("overview.degradedCount", health.warning),
            ].join(t("common.sep"))
          : t("overview.failingCount", health.failing)}
      </StatusPill>
    )
  if (health.worst === "warn")
    return <StatusPill health="warn">{t("overview.degradedCount", health.warning)}</StatusPill>
  if (health.worst === "progress")
    return <StatusPill health="progress">{t("status.rollingOut")}</StatusPill>
  return <StatusPill health="ok">{t("overview.healthy")}</StatusPill>
}

function Suggestions({ project, data }: { project: string; data: Project }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const gaps = useQuery(projectGapsQuery(project))
  const items = gaps.data?.items ?? []
  if (gaps.isPending)
    return (
      <div aria-busy="true">
        <span className="sr-only">{t("project.suggestionsLoading")}</span>
        <Skeleton className="h-8 w-32" />
      </div>
    )
  if (items.length === 0) return null
  return (
    <>
      <Button variant="ghost" size="sm" onClick={() => setOpen(true)}>
        <LightbulbIcon aria-hidden="true" data-icon="inline-start" />
        {t("project.suggestions", suggestionsOf(items).length)}
      </Button>
      <Drawer
        open={open}
        onOpenChange={setOpen}
        title={t("gap.title")}
        description={t("project.suggestionsBody")}
        closeLabel={t("common.close")}
      >
        <GapList gaps={items} project={project} document={data} />
        {gaps.data && gaps.data.errors.length > 0 ? (
          <p className="type-meta text-muted-foreground">{t("gap.unreadable")}</p>
        ) : null}
      </Drawer>
    </>
  )
}

function useProblems(project: string) {
  const { data, error, refetch } = useQuery(projectProblemsQuery(project))
  // With the databases' own workloads, which the server's list names too.
  const document = useQuery(projectQuery(project)).data
  const services = document?.services ?? []
  // The same object as long as every read answers the same.
  const judged = useRef(document)
  useEffect(() => {
    if (judged.current && judged.current !== document) void refetch({ cancelRefetch: false })
    judged.current = document
  }, [document, refetch])
  // While an earlier answer shows, the page's banner says that the cluster does not answer.
  const failed = error !== null && !(data && isUnreachable(error))
  return { problems: data?.items ?? [], services, unchecked: failed || !!data?.errors.length }
}

/** Needs attention: the server's list of what is wrong, then failing backups. `className` puts it
 * in a page column of its own, above the map. */
function Problems({ project, className }: { project: string; className?: string }) {
  const { problems, services, unchecked } = useProblems(project)
  const backups = failingCoverage(useBackups(project).data?.coverage ?? [])
  const none = problems.length === 0 && backups.length === 0
  if (none && !unchecked) return null
  const card = none ? (
    <ProblemsUnchecked />
  ) : (
    <ProblemsCard
      project={project}
      problems={problems}
      services={services}
      backups={backups}
      unchecked={unchecked}
    />
  )
  return className ? <PageColumn className={className}>{card}</PageColumn> : card
}

interface ProblemsProps {
  project: string
  problems: Schemas.ListedProblem[]
  services: Service[]
  backups: Coverage[]
}

function ProblemsCard({ unchecked, ...list }: ProblemsProps & { unchecked: boolean }) {
  const t = useT()
  return (
    <section aria-labelledby="project-problems">
      <Card variant="list">
        <CardHeader className="flex items-center">
          <CardTitle className="flex items-baseline">
            <h2 id="project-problems" className="type-heading">
              {t("attention.title")}
            </h2>
            <span className="ml-2.5 type-meta font-normal text-muted-foreground">
              {list.problems.length + list.backups.length}
            </span>
          </CardTitle>
        </CardHeader>
        <CardContent>
          <ProblemList {...list} />
          {unchecked ? (
            <div className="border-t border-rule px-4 py-3">
              <ProblemsUnchecked />
            </div>
          ) : null}
        </CardContent>
      </Card>
    </section>
  )
}

function ProblemList({ project, problems, services, backups }: ProblemsProps) {
  const t = useT()
  const phone = useMedia(PHONE)
  const [all, setAll] = useState(false)
  const limit = phone ? PROBLEMS_SHOWN_PHONE : PROBLEMS_SHOWN
  const shown = all || problems.length <= limit + 1 ? problems : problems.slice(0, limit)
  return (
    <>
      <ul className="flex flex-col">
        {shown.map((problem) =>
          problem.project ? (
            <ProblemGroupRow
              key={problem.id}
              project={project}
              problem={problem}
              services={services.filter((s) => problem.services.some(({ id }) => id === s.id))}
            />
          ) : (
            <li key={problem.id} className="border-t border-rule first:border-t-0">
              <ClusterProblem problem={problem} on="project" />
            </li>
          ),
        )}
        {backups.map((c) => (
          <BackupProblemRow key={`${c.target.kind}/${c.target.name}`} coverage={c} />
        ))}
      </ul>
      {shown.length < problems.length || all ? (
        <div className="border-t border-rule px-2 py-1.5">
          <Button variant="ghost" size="xs" onClick={() => setAll(!all)}>
            {all ? t("services.showFewer") : t("services.showAll", problems.length)}
          </Button>
        </div>
      ) : null}
    </>
  )
}

function BackupProblemRow({ coverage }: { coverage: Coverage }) {
  const t = useT()
  return (
    <li className="flex items-center gap-x-4 border-t border-rule px-4 py-3 first:border-t-0">
      <ArchiveIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          <span className="font-semibold" translate="no">
            {coverage.target.kind === "namespace" ? t("backups.namespace") : coverage.target.name}
          </span>
          <CoverageState coverage={coverage} />
        </div>
        <span className="type-meta text-muted-foreground">{toolsOf(coverage).join(", ")}</span>
      </div>
    </li>
  )
}

function MapView({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const events = useProjectEvents(project)
  const wide = useMedia(WIDE)
  const select = (id?: string) =>
    void navigate({ search: (previous) => ({ ...previous, service: id }) })
  const activity = (
    <div className="flex flex-col gap-7">
      <Resources project={project} data={data} unreadable={unreadable} />
      <Activity
        project={project}
        services={data.services}
        events={events}
        unreadable={unreadable}
        framed={!wide}
      />
    </div>
  )
  return (
    <>
      <Problems project={project} className="mb-4 shrink-0" />
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.services)} />
      <ProjectMap project={project} data={data} selected={search.service} onSelect={select}>
        {wide ? (
          <aside className="w-80 shrink-0 overflow-y-auto border-l border-main px-5 py-5">
            {activity}
          </aside>
        ) : null}
      </ProjectMap>
      {wide ? null : <PageColumn className="mt-6 mb-12 shrink-0">{activity}</PageColumn>}
    </>
  )
}

function ListView({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  // After Back, Forward or a link, the filter box starts again from the URL.
  const entry = useHistoryIndex()
  const typed = useLocationText((search) => projectSearch.parse(search).q ?? "")
  const events = useProjectEvents(project)
  const phone = useMedia(PHONE)
  const databases = useProjectDatabases(project)
  const refused = (resources: readonly string[]) => refusedAmong(unreadable, resources)
  const activity = (
    <Activity
      project={project}
      services={data.services}
      events={events}
      unreadable={unreadable}
      framed
    />
  )
  const services = (
    <div className="flex flex-col gap-3">
      <RefusedKinds errors={refused(refusedPlaces.services)} />
      <ServicesTable
        key={entry}
        project={project}
        data={data}
        databases={databases}
        typed={typed}
      />
    </div>
  )
  const resources = <Resources project={project} data={data} unreadable={unreadable} />
  if (phone)
    return (
      <PageColumn gap="md" className="mb-12">
        <Problems project={project} />
        {services}
        {resources}
        {activity}
      </PageColumn>
    )
  return (
    <PageColumn gap="md" className="mb-12">
      <Problems project={project} />
      {/* Activity sits under the services, so the two columns end close together. */}
      <div className="@container">
        <div className="overview-columns">
          <div className="flex min-w-0 flex-col">{services}</div>
          <div className="flex min-w-0 flex-col gap-7 empty:hidden">{resources}</div>
          <div className="min-w-0">{activity}</div>
        </div>
      </div>
    </PageColumn>
  )
}
