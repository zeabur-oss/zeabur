import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useState } from "react"
import ListBulletsIcon from "~icons/ph/list-bullets"
import TreeStructureIcon from "~icons/ph/tree-structure"

import { reading, type Reading, type Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { useDatabases } from "@/components/databases"
import { CreateServiceButton } from "@/components/add/menu"
import { OutsideEmpty, OutsideNotice } from "@/components/outside-notice"
import { Freshness } from "@/components/freshness"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ProjectDeleting, useDeletion } from "@/components/project-deleting"
import { BuildWarning, refusedAmong, RefusedKinds, UnreadKinds } from "@/components/refused"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { useT } from "@/i18n"
import { useHistoryIndex, useLocationText } from "@/lib/history"
import { PHONE } from "@/lib/media"
import { useOutside, useProjectSummary } from "@/lib/project-name"
import { projectView } from "@/lib/stores"
import { mapReadable } from "@/model/layout"
import { projectTitle } from "@/model/project"
import { needsAttention, statusOf, type Project } from "@/model/service"
import { mapLayout, ProjectMap } from "@/routes/project/architecture"
import { NeedsAttention } from "@/routes/project/attention"
import { ProjectData, refusedPlaces } from "@/routes/project/data"
import { NextStep } from "@/routes/project/next-step"
import { ProjectMenu } from "@/routes/project/project-menu"
import { ServicesTable } from "@/routes/project/services-table"
import { PodAlerts } from "@/routes/project/suspects"
import { projectSearch, type ProjectView } from "@/routes/search"

const route = getRouteApi("/projects/$project")

export function ProjectPage() {
  const { project } = route.useParams()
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

/** The canvas the map would get on this screen, before it is drawn: it fills the window below the
 * header and the problems, and keeps its least height (`min-h-140`). */
function mapCanvas(broken: boolean): [number, number] {
  const main = document.querySelector("main")
  const width = main?.clientWidth ?? window.innerWidth
  return [width, Math.max(560, window.innerHeight - (broken ? 240 : 100))]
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

/** What the page shows. Without a service, whether the project is `empty` is known only once its
 * databases are, and until then there is no view. */
function useShown(project: string, data: Project, unreadable: Schemas.Status[]) {
  const view = useView(project, data)
  const databases = reading(useDatabases(project))
  const refused = refusedAmong(unreadable, refusedPlaces.services)
  const bare = data.services.length === 0 && refused.length === 0
  const none = databases.state === "known" && databases.data.items.length === 0
  const hidden = bare && (none || databases.state !== "known")
  return {
    databases,
    empty: bare && none && databases.data.errors.length === 0,
    view: hidden ? undefined : view,
  }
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
  const { databases, empty, view } = useShown(project, data, unreadable)
  const outside = useOutside(project)
  return (
    <>
      <Header project={project} data={data} unreadable={unreadable} view={view} />
      {outside && view ? (
        <PageColumn className="mb-4">
          <OutsideNotice namespace={outside} />
        </PageColumn>
      ) : null}
      <BuildWarning errors={unreadable} />
      <DatabasesUnread read={databases} bare={!view} />
      {empty ? <NoServices project={project} /> : null}
      <PodAlerts project={project}>
        {view === "map" ? (
          <MapView project={project} data={data} unreadable={unreadable} />
        ) : view === "list" ? (
          <ListView project={project} data={data} unreadable={unreadable} />
        ) : null}
      </PodAlerts>
    </>
  )
}

/** That the databases are not known: `bare` when the page has nothing else to show meanwhile. */
function DatabasesUnread({
  read,
  bare,
}: {
  read: Reading<Schemas.ProjectDatabases>
  bare: boolean
}) {
  const t = useT()
  if (read.state === "failed")
    return (
      <PageColumn className="mb-4">
        <Problem error={read.error} />
      </PageColumn>
    )
  if (!bare || (read.state === "known" && !read.data.errors.length)) return null
  return (
    <PageColumn>
      {read.state === "known" ? (
        <UnreadKinds errors={read.data.errors} />
      ) : (
        <LoadingRows label={t("common.loading")} rows={4} />
      )}
    </PageColumn>
  )
}

function NoServices({ project }: { project: string }) {
  const outside = useOutside(project)
  if (!outside) return <NextStep project={project} />
  return (
    <PageColumn className="mb-12">
      <OutsideEmpty namespace={outside} />
    </PageColumn>
  )
}

function Header({
  project,
  data,
  unreadable,
  view,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
  view?: ProjectView
}) {
  const t = useT()
  const navigate = route.useNavigate()
  const document = useQuery(projectQuery(project))
  const details = useProjectSummary(project)
  const added = !useOutside(project)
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
            details?.displayName ? (
              <span className="type-meta text-muted-foreground" translate="no">
                {project}
              </span>
            ) : undefined
          }
          description={
            details?.description ? (
              <span className="whitespace-pre-line">{details.description}</span>
            ) : undefined
          }
          actions={
            <span className="flex flex-wrap items-center gap-3">
              <Freshness project={project} updatedAt={document.dataUpdatedAt} />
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
              <span className="flex items-center gap-3">
                {added && view ? <CreateServiceButton project={project} /> : null}
                <ProjectMenu project={project} data={data} unreadable={unreadable} />
              </span>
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
  const select = (id?: string) =>
    void navigate({ search: (previous) => ({ ...previous, service: id }) })
  return (
    <>
      <NeedsAttention
        project={project}
        data={data}
        unreadable={unreadable}
        className="mb-4 shrink-0"
      />
      <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.services)} />
      <ProjectMap project={project} data={data} selected={search.service} onSelect={select} />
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
  const t = useT()
  // After Back, Forward or a link, the filter box starts again from the URL.
  const entry = useHistoryIndex()
  const typed = useLocationText((search) => projectSearch.parse(search).q ?? "")
  const databases = useProjectDatabases(project)
  // The domain column is empty where routes may not be listed.
  const refused = refusedAmong(unreadable, [...refusedPlaces.services, ...refusedPlaces.routes])
  return (
    <PageColumn gap="lg" className="mb-12">
      <NeedsAttention project={project} data={data} unreadable={unreadable} />
      <section aria-labelledby="project-services" className="flex flex-col gap-3">
        <SectionHeader
          id="project-services"
          title={t("project.services")}
          count={data.services.length + databases.length}
        />
        <RefusedKinds errors={refused} />
        <ServicesTable
          key={entry}
          project={project}
          data={data}
          databases={databases}
          typed={typed}
        />
      </section>
    </PageColumn>
  )
}
