// Loads one project and its events for the project pages, with one loading and one error state.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useMemo, type ReactNode } from "react"
import LockSimpleIcon from "~icons/ph/lock-simple"

import { isStatus, reading, shownData, toProblem, type Schemas } from "@/api/client"
import {
  eventsAboutQuery,
  eventsQuery,
  projectQuery,
  projectsQuery,
  whoamiQuery,
} from "@/api/queries"
import { EmptyPage } from "@/components/empty-page"
import { LoadingRows, MissingProject } from "@/components/page"
import { PageTabsList } from "@/components/page-tabs"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { usePlace } from "@/lib/place"
import { withoutDatabases } from "@/model/database-parts"
import { lacksProjectRole } from "@/model/members"
import { projectTitle } from "@/model/project"
import type { Event, Project } from "@/model/service"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Tabs, TabsContent, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

const noEvents: Event[] = []

export function useProjectEvents(project: string) {
  return reading(useQuery(eventsQuery(project)))
}

/** The events about `objects`, as `asRegarding` names them. */
export function useEventsAbout(project: string, objects: readonly string[]): Event[] {
  return useQuery(eventsAboutQuery(project, objects)).data ?? noEvents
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
export const restartKinds = ["deployments.apps", "statefulsets.apps", "daemonsets.apps"] as const
export const pauseKinds = [...restartKinds, "cronjobs.batch"] as const

/** Where the project's pages show a kind the person may not list: the section its objects feed. */
export const refusedPlaces = {
  /** The services and their pods. */
  services: [...restartKinds, "jobs.batch", "cronjobs.batch", "pods"],
  events: ["events.events.k8s.io"],
  /** Domains: the objects that route to a service. */
  routes: ["ingresses.networking.k8s.io", "httproutes.gateway.networking.k8s.io"],
  /** Kubernetes Services. */
  endpoints: ["services"],
  /** The nodes a node port opens on; without them a node port has no node address. */
  nodes: ["nodes"],
  policies: ["networkpolicies.networking.k8s.io"],
  /** Where variables come from. */
  config: ["secrets", "configmaps"],
  claims: ["persistentvolumeclaims"],
} as const

/** The kinds a tab of the service page shows in place: Variables, Networking, Storage, Events.
 * The rest (pods, workloads) share one line under the service's header. */
export const inServiceTabs: readonly string[] = [
  ...refusedPlaces.config,
  ...refusedPlaces.routes,
  ...refusedPlaces.endpoints,
  ...refusedPlaces.nodes,
  ...refusedPlaces.policies,
  ...refusedPlaces.claims,
  ...refusedPlaces.events,
]
