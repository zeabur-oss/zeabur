import { queryOptions } from "@tanstack/react-query"

import { isStatus, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { reviewOnce, refresh, refreshProject, changed, POLL, soon } from "@/api/query-client"
import { clusterDisksQuery } from "@/api/queries/storage"
import { backupProjectsQuery } from "@/api/queries/backups"

/** Reads a project again after a change to it, and lets its pages follow what comes of it. */
export const projectChanged = (project: string) => {
  changed.set(project, Date.now())
  void refresh(clusterDisksQuery)
  void refresh(backupProjectsQuery)
  return refreshProject(project)
}

/** The plan of a change to a project; writes nothing. */
export const projectPlanQuery = (project: string, ask: Schemas.ProjectPlanRequest) =>
  queryOptions({
    queryKey: ["plan", project, ask],
    queryFn: async ({ signal }) =>
      await zeabur.planProject(project, { changes: ask.changes }, { signal }),
    ...reviewOnce,
  })

export const projectsQuery = queryOptions({
  queryKey: ["projects"],
  queryFn: async ({ signal }) => await zeabur.listProjects({ signal }),
})

export const projectNamesQuery = queryOptions({
  queryKey: ["projects", "names"],
  queryFn: async ({ signal }) => await zeabur.listProjectNames({ signal }),
})

/** The role can go before the namespace. Only then do we need the project list. */
export const deletionFallbackQuery = (error: Error | null) =>
  queryOptions({
    ...projectNamesQuery,
    enabled: !!error && !isStatus(error, 404),
    staleTime: 0,
    refetchInterval: POLL,
  })

/** What every project uses now, for the projects page: one read, when the page opens. */
export const projectsUsageQuery = queryOptions({
  queryKey: ["cluster", "project-usage"],
  queryFn: async ({ signal }) => await zeabur.getProjectsUsage({ signal }),
  retryOnMount: false,
})

/** A Job another object controls (a CronJob's run, a build) belongs to that object, not the list of services. The cached document keeps it, so its service page still opens. */
export function withoutOwnedJobs<
  T extends { services: Pick<Schemas.Service, "kind" | "ownerReferences">[] },
>(document: T): T {
  const owned = (service: Pick<Schemas.Service, "kind" | "ownerReferences">) =>
    service.kind === "Job" &&
    (service.ownerReferences ?? []).some((owner) => owner.controller === true)
  return { ...document, services: document.services.filter((service) => !owned(service)) }
}

/**
 * A project. Its pages read it again while something in it moves (`ProjectUpdates`), with what
 * is worked out from it (`refreshFollowers`).
 */
export const projectQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project],
    queryFn: async ({ signal }) => await zeabur.getProject(project, { signal }),
    // A form that says the read failed also mounts parts that read it, and would load forever.
    retryOnMount: false,
    select: withoutOwnedJobs,
  })

export const namespaceQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "namespace"],
    queryFn: async ({ signal }) => await zeabur.getProjectNamespace(project, { signal }),
  })

/** What people and tools changed in the project, or in one workload of it ("Deployment/web"). */
export const projectChangesQuery = (project: string, workload?: string) =>
  queryOptions({
    queryKey: ["project", project, "timeline", "changes", workload],
    queryFn: async ({ signal }) =>
      await zeabur.getProjectTimeline(project, { changes: true, workload }, { signal }),
    refetchInterval: (query) => soon(query),
  })

/** The role and the commands that give the person the right to change a project's namespace. */
export const namespaceAccessQuery = (project: string, manage: boolean) =>
  queryOptions({
    queryKey: ["project", project, "namespace-access", manage],
    queryFn: async ({ signal }) =>
      await zeabur.getNamespaceAccessRequest(project, { manage }, { signal }),
    staleTime: 60_000,
  })
