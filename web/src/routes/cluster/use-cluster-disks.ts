// The disks of the whole cluster: one read says which namespaces have claims, and each of those is
// then read as its project's disks page reads it.
import { useQueries, useQuery, type UseQueryResult } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import {
  clusterClaimsQuery,
  databasesQuery,
  projectQuery,
  projectsQuery,
  storageQuery,
  volumesQuery,
} from "@/api/queries"
import { withoutDatabases } from "@/model/database-parts"
import { diskOrder, type ProjectDisk } from "@/model/project-disks"
import { projectTitle } from "@/model/project"
import { readDisks, type DiskReads } from "@/routes/project/use-project-disks"

export type ClusterDisk = ProjectDisk & {
  project: string
  /** The project as a person knows it; absent for a component's disk. */
  title?: string
  /** A component's: listed, with no action. */
  component: boolean
}

const nothing = { services: [], resources: [] }
const unasked = { data: undefined, error: null, isLoadingError: false, isPending: false }

type View = Pick<
  UseQueryResult<Schemas.ProjectDocument>,
  "data" | "error" | "isLoadingError" | "isPending"
>

/** A component's namespace has no project to read. */
const noProject: View = { data: undefined, error: null, isLoadingError: false, isPending: false }

function readProject(view: View) {
  const data = shownData(view)
  return {
    whole: data ?? nothing,
    data: data ? withoutDatabases(data) : nothing,
    unreadable: data?.errors ?? [],
    pending: view.isPending,
    failed: isUnread(view),
    error: unreadWhy(view),
  }
}

function readNamespace({
  project,
  title,
  component,
  view = noProject,
  ...queries
}: Pick<ClusterDisk, "project" | "title" | "component"> &
  Pick<DiskReads, "databases" | "storage" | "volumes"> & { view?: View }) {
  const { pending, failed, error, ...whole } = readProject(view)
  const read = readDisks({ ...queries, ...whole })
  return {
    ...read,
    project,
    pending: read.pending || pending,
    complete: read.complete && !failed,
    error: error ?? read.error,
    disks: read.disks.map((disk): ClusterDisk => ({ ...disk, project, title, component })),
  }
}

export function useClusterDisks() {
  const claims = useQuery(clusterClaimsQuery)
  const projects = useQuery(projectsQuery)
  const namespaces = [...new Set(claims.data?.items.map((c) => c.namespace ?? "") ?? [])]
  // Without the list of projects, each namespace may be one.
  const listed = (name: string) => projects.data?.items.find((p) => p.name === name)
  const isProject = (name: string) => projects.data === undefined || listed(name)?.adopted === true
  const adopted = namespaces.filter(isProject)
  const storage = useQueries({ queries: namespaces.map((n) => storageQuery(n)) })
  const volumes = useQueries({ queries: namespaces.map((n) => volumesQuery(n)) })
  const views = useQueries({ queries: adopted.map((n) => projectQuery(n)) })
  // A database that starts changes no disk, so nothing here follows it.
  const databases = useQueries({
    queries: adopted.map((n) => ({ ...databasesQuery(n), refetchInterval: false as const })),
  })
  const components = new Set(claims.data?.components)
  const reads = namespaces.map((project, i) => {
    const at = adopted.indexOf(project)
    const component = !isProject(project)
    // A namespace that is no project is called a component's only when it is known to be one.
    const other = components.has(project) ? undefined : project
    return readNamespace({
      project,
      component,
      title: component ? other : projectTitle(listed(project), project),
      view: views[at],
      databases: databases[at] ?? unasked,
      storage: storage[i] ?? unasked,
      volumes: volumes[i] ?? unasked,
    })
  })
  return {
    pending: claims.isPending || projects.isPending || reads.some((r) => r.pending),
    disks: reads
      .flatMap((r) => r.disks)
      .toSorted((a, b) => Number(a.component) - Number(b.component) || diskOrder(a, b)),
    of: (project: string) => reads.find((r) => r.project === project),
    error: isUnread(claims) ? claims.error : reads.find((r) => r.error)?.error,
    refusals: [...(claims.data?.errors ?? []), ...reads.flatMap((r) => r.refusals)],
    complete: !isUnread(claims) && !claims.data?.errors.length && reads.every((r) => r.complete),
    /** The bound cut the list of claims. */
    partial: claims.data?.partial === true,
    missing: reads.find((r) => r.missing)?.missing,
  }
}
