// Loads one project and its events for the project pages, with one loading and one error state.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useMemo, type ReactNode } from "react"
import LockSimpleIcon from "~icons/ph/lock-simple"

import { isStatus, reading, shownData, toProblem, type Schemas } from "@/api/client"
import { eventsQuery } from "@/api/queries/events"
import { projectQuery, projectsQuery } from "@/api/queries/projects"
import { whoamiQuery } from "@/api/queries/session"
import { EmptyPage } from "@/components/empty-page"
import { LoadingRows, MissingProject } from "@/components/page"
import { PageTabsList } from "@/components/page-tabs"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { usePlace } from "@/lib/place"
import { withoutDatabases } from "@/model/database-parts"
import { lacksProjectRole } from "@/model/members"
import { projectTitle } from "@/model/project"
import type { Project } from "@/model/service"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Tabs, TabsContent, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

export function useProjectEvents(project: string) {
  return reading(useQuery(eventsQuery(project)))
}

export function ProjectData({
  project,
  children,
}: {
  project: string
  children: (data: Project, unreadable: Schemas.Status[]) => ReactNode
}) {
  const t = useT()
  const view = useQuery(projectQuery(project))
  const data = shownData(view)
  const folded = useMemo(() => data && withoutDatabases(data), [data])
  if (view.isPending)
    return (
      <PageColumn className="my-6">
        <LoadingRows label={t("common.loading")} rows={6} />
      </PageColumn>
    )
  // A failed refresh keeps what was read; the header's freshness says it failed.
  if (!data || !folded)
    return (
      <PageColumn width="content" gap="lg" className="my-6 md:my-8">
        <Unread project={project} error={view.error} />
      </PageColumn>
    )
  // A database's own workloads show as the database (model/database-parts).
  return children(folded, data.errors)
}

function Unread({ project, error }: { project: string; error: unknown }) {
  const t = useT()
  const whoami = useQuery(whoamiQuery).data
  const summary = useQuery(projectsQuery).data?.items.find((p) => p.name === project)
  const place = usePlace()
  const problem = toProblem(error)
  if (isStatus(error, 404) && problem.type !== "about:blank")
    return <MissingProject project={project} />
  if (!lacksProjectRole(problem, whoami))
    return place.entry === "data" ? (
      <UnreadData error={error} />
    ) : (
      <>
        <PageHeader title={projectTitle(summary, project)} />
        <Problem error={error} />
      </>
    )
  return (
    <EmptyPage
      icon={LockSimpleIcon}
      title={t("project.noRole", projectTitle(summary, project))}
      text={t("project.noRoleBody")}
    />
  )
}

const dataRoute = getRouteApi("/projects/$project/data")

function UnreadData({ error }: { error: unknown }) {
  const { tab = "disks" } = dataRoute.useSearch()
  const navigate = dataRoute.useNavigate()
  return (
    <DataTabs tab={tab} navigate={navigate}>
      <TabsContent value={tab} className="mt-6">
        <Problem error={error} />
      </TabsContent>
    </DataTabs>
  )
}

export function DataTabs({
  tab,
  navigate,
  children,
}: {
  tab: string
  navigate: ReturnType<typeof dataRoute.useNavigate>
  children: ReactNode
}) {
  const t = useT()
  return (
    <>
      <PageHeader title={t("project.entry.data")} />
      <Tabs
        variant="page"
        value={tab}
        onValueChange={(next) =>
          void navigate({ search: { tab: next === "backups" ? next : undefined } })
        }
      >
        <PageTabsList ruled>
          <TabsTrigger value="disks">{t("data.disks")}</TabsTrigger>
          <TabsTrigger value="backups">{t("backups.title")}</TabsTrigger>
        </PageTabsList>
        {children}
      </Tabs>
    </>
  )
}
