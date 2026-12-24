// Loads one project and its events for the project pages, with one loading and one error state.
import { useQuery } from "@tanstack/react-query"
import { useMemo, type ReactNode } from "react"

import { isStatus, toProblem, type Schemas } from "@/api/client"
import { eventsQuery, projectQuery, projectsQuery, whoamiQuery } from "@/api/queries"
import { LoadingRows, MissingProject } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { withoutDatabases } from "@/model/database-parts"
import { lacksProjectRole } from "@/model/members"
import { projectTitle } from "@/model/project"
import type { Event, Project } from "@/model/service"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const noEvents: Event[] = []

export function useProjectEvents(project: string): Event[] {
  return useQuery(eventsQuery(project)).data?.items ?? noEvents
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
  const folded = useMemo(() => view.data && withoutDatabases(view.data), [view.data])
  if (view.isPending)
    return (
      <PageColumn className="my-6">
        <LoadingRows label={t("common.loading")} rows={6} />
      </PageColumn>
    )
  // A failed refresh keeps what was read; the header's freshness says it failed.
  if (!view.data || !folded)
    return (
      <PageColumn className="my-6">
        <Unread project={project} error={view.error} />
      </PageColumn>
    )
  // A database's own workloads show as the database (model/database-parts).
  return children(folded, view.data.errors)
}

function Unread({ project, error }: { project: string; error: unknown }) {
  const t = useT()
  const whoami = useQuery(whoamiQuery).data
  const summary = useQuery(projectsQuery).data?.items.find((p) => p.name === project)
  if (isStatus(error, 404)) return <MissingProject project={project} />
  if (!lacksProjectRole(toProblem(error), whoami)) return <Problem error={error} />
  return (
    <Empty variant="outline">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="forbidden" />
        </EmptyMedia>
        <EmptyTitle>{t("project.noRole", projectTitle(summary, project))}</EmptyTitle>
        <EmptyDescription>{t("project.noRoleBody")}</EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}

/** Where the project's pages show a kind the person may not list: the section its objects feed. */
export const refusedPlaces = {
  /** The services and their pods. */
  services: [
    "deployments.apps",
    "statefulsets.apps",
    "daemonsets.apps",
    "jobs.batch",
    "cronjobs.batch",
    "pods",
  ],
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

/** The kinds services are made from. Domains and disks follow from them. */
export const workloadKinds: readonly string[] = refusedPlaces.services.filter((k) => k !== "pods")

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
