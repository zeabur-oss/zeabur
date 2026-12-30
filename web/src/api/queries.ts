import {
  keepPreviousData,
  QueryClient,
  queryOptions,
  type DataTag,
  type QueryKey,
} from "@tanstack/react-query"

import { ApiError, isStatus, isUnreachable, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"

/** `setTimeout` fires at once for a delay above 2^31 - 1 ms. */
const MAX_TIMEOUT = 2 ** 31 - 1

export function retryRead(failures: number, error: unknown): boolean {
  const refused =
    error instanceof ApiError && error.status >= 400 && error.status < 500 && error.status !== 429
  return !refused && failures < 2
}

/** Else TanStack Query's default backoff (`defaultRetryDelay`, not exported). */
export function retryDelay(failures: number, error: unknown): number {
  if (error instanceof ApiError && error.retryAfter !== undefined)
    return Math.min(error.retryAfter * 1000, MAX_TIMEOUT)
  return Math.min(1000 * 2 ** failures, 30_000)
}

// Mutations are never retried: a change is never sent twice on its own.
export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: retryRead,
      retryDelay,
      staleTime: 10_000,
      refetchOnWindowFocus: false,
    },
  },
})

/** The query cache's own view of one query, for a banner that outlives a refetch. */
export const errorOf = (client: QueryClient, query: { queryKey: QueryKey }) =>
  client.getQueryState(query.queryKey)?.error ?? null

/** Whether a cache event is about this query. */
export const isEventOf = (event: { query: { queryHash: string } }, query: { queryKey: QueryKey }) =>
  event.query.queryHash === JSON.stringify(query.queryKey)

/** What every plan query shares: a plan writes nothing, is read once, and is dropped with its dialog. */
export const reviewOnce = { retry: false, staleTime: Infinity, gcTime: 0 } as const

/** Marks the query as out of date, so a page showing it reads it again. */
export const refresh = (query: { queryKey: QueryKey }, exact = false) =>
  queryClient.invalidateQueries({ queryKey: query.queryKey, exact })

/** Puts the server's answer to a write in place of what the query holds. */
export const setQueryData = <T>(query: { queryKey: DataTag<QueryKey, T, Error> }, data: T) =>
  queryClient.setQueryData(query.queryKey, data)

/** Everything read of a project (its logs excepted when `logs` is false). */
export const refreshProject = (project: string, { logs = true } = {}) =>
  queryClient.invalidateQueries({
    queryKey: ["project", project],
    predicate: logs ? undefined : (query) => query.queryKey[2] !== "logs",
  })

/** How long after a change its controllers may take to start on it. */
const REACTS_WITHIN = 60_000

const changed = new Map<string, number>()

/** Reads a project again after a change to it, and lets its pages follow what comes of it. */
export const projectChanged = (project: string) => {
  changed.set(project, Date.now())
  void refresh(clusterDisksQuery)
  void refresh(backupProjectsQuery)
  return refreshProject(project)
}

export const changedRecently = (project: string) =>
  Date.now() - (changed.get(project) ?? 0) < REACTS_WITHIN

/** The project list: how a project is named and described. */
export const refreshProjects = () => queryClient.invalidateQueries({ queryKey: ["projects"] })

/** The objects lists of a project. */
export const refreshObjects = (project: string) =>
  queryClient.invalidateQueries({ queryKey: ["project", project, "objects"] })

/** Every history read from the metrics store. */
export const refreshHistories = () =>
  queryClient.invalidateQueries({
    predicate: (query) => query.queryKey[0] === "project" && query.queryKey[2] === "history",
  })

/** The plan of a change to a project; writes nothing. */
export const projectPlanQuery = (project: string, ask: Schemas.ProjectPlanRequest) =>
  queryOptions({
    queryKey: ["plan", project, ask],
    queryFn: async ({ signal }) =>
      await zeabur.planProject(project, { changes: ask.changes, resume: ask.resume }, { signal }),
    ...reviewOnce,
  })

export const POLL = 5_000

/** What moves for longer, such as a replica that never starts, is read at `SLOW_POLL`. */
const MOVES_FAST_FOR = 10 * 60_000
const SLOW_POLL = 30_000

type Asked = { state: { error: unknown } }

/** Since when each query's answers say that something moves. */
const movingSince = new WeakMap<Asked, number>()

function paceOf(query: Asked, fast: number) {
  const since = movingSince.get(query) ?? Date.now()
  movingSince.set(query, since)
  return Date.now() - since < MOVES_FAST_FOR ? fast : SLOW_POLL
}

/**
 * When to read what a project's page shows again on its own: soon while it `moves`, and while the
 * last read got no answer, in full or in part (`errors`). A refusal is an answer. Else the page
 * waits for a change of the project (`ProjectUpdates`).
 */
export function soon(
  query: Asked,
  moves = false,
  errors: Schemas.Status[] = [],
  fast = POLL,
): number | false {
  if (!moves) movingSince.delete(query)
  if (isUnreachable(query.state.error) || errors.some((e) => e.code >= 500)) return POLL
  return moves && paceOf(query, fast)
}

/** As `soon`, and for a while after a change made here: what moves after it counts from it. */
export const pace: (project: string, ...asked: Parameters<typeof soon>) => number | false = (
  project,
  query,
  moves,
  errors,
) => (changedRecently(project) ? soon(query, false, errors) || POLL : soon(query, moves, errors))

export interface PollOptions {
  poll?: boolean
}

export const whoamiQuery = queryOptions({
  queryKey: ["whoami"],
  queryFn: async ({ signal }) => await zeabur.getWhoAmI({ signal }),
  staleTime: Infinity,
})

export const sessionQuery = queryOptions({
  queryKey: ["session"],
  queryFn: async ({ signal }) => await zeabur.getSession({ signal }),
  staleTime: 30_000,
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
    select: withoutOwnedJobs,
  })

/** A project's databases, from the answer that has its services. */
export const databasesQuery = (project: string) =>
  queryOptions({ ...projectQuery(project), select: ({ databases }) => databases })

type Store = Pick<Schemas.Database, "status" | "pods"> &
  Partial<Pick<Schemas.Database, "backups" | "restored">>

/** Whether one of a project's databases or object stores is on its way: it changes, a member that
 * should run is not up, or a backup of it runs. As the server says it of services (`inProgress`). */
export const starting = (stores: Store[] = []) =>
  stores.some(
    ({ status, pods, backups, restored }) =>
      restored?.stage === "restoring" ||
      status.health === "progress" ||
      pods.some(
        (pod) =>
          !pod.terminating &&
          pod.phase !== "Failed" &&
          (pod.health === "fail" || pod.health === "warn"),
      ) ||
      backups?.runs.some((run) => run.outcome === "running"),
  )

/** What changes with a project's objects, so it is read again when they changed. */
const followers = [
  "alerts",
  "backups",
  "builds",
  "database-readers",
  "events",
  "problems",
  "rollout",
  "timeline",
  "trace",
  "usage",
  "volume-restores",
]
const stores = ["databases", "object-storage"]

/** Reads again, of what a page shows, all that changes with the project's objects. Its databases and
 * object stores are left out when it is they that changed: an answer can differ from the one before
 * by its time alone. */
export const refreshFollowers = (project: string, storesChanged: boolean) => {
  const names = new Set<unknown>(storesChanged ? followers : [...followers, ...stores])
  return queryClient.invalidateQueries(
    {
      queryKey: ["project", project],
      predicate: (query) => names.has(query.queryKey[2]),
    },
    { cancelRefetch: false },
  )
}

export const namespaceQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "namespace"],
    queryFn: async ({ signal }) => await zeabur.getProjectNamespace(project, { signal }),
  })

export const eventsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "events"],
    queryFn: async ({ signal }) => await zeabur.listProjectEvents(project, undefined, { signal }),
    refetchInterval: (query) => soon(query),
  })

/** Encoded length of the objects in one request, so its address stays below the 8 KiB many proxies accept. */
const OBJECTS_LENGTH = 6000

/** `objects` as comma-separated lists that each fit in one request. */
function objectLists(objects: readonly string[]): string[] {
  const lists: string[] = []
  for (const object of objects) {
    const longer = [...lists.slice(-1), object].join(",")
    if (encodeURIComponent(longer).length > OBJECTS_LENGTH) lists.push(object)
    else lists.splice(-1, 1, longer)
  }
  return lists
}

/** The newest events about `objects` (`Deployment/web`, `Pod/web-1`), the main one first. The server
 * picks them before it cuts the list, so the project's other events take no place. While a replica
 * comes or goes, the events of the same main object stay. */
export const eventsAboutQuery = (project: string, objects: readonly string[]) =>
  queryOptions({
    queryKey: ["project", project, "events", objects],
    queryFn: async ({ signal }) => {
      const reads = objectLists(objects).map((regarding) =>
        zeabur.listProjectEvents(project, { regarding }, { signal }),
      )
      return (await Promise.all(reads)).flatMap((read) => read.items)
    },
    placeholderData: (shown, before) => (before?.queryKey[3][0] === objects[0] ? shown : undefined),
    refetchInterval: (query) => soon(query),
    refetchIntervalInBackground: false,
  })

/** The templates deployed in a project, with what each install was given. */
export const deployedTemplatesQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "objects", "templates"],
    queryFn: async ({ signal }) => await zeabur.getDeployedTemplates(project, { signal }),
  })

export const configMapsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "configmaps"],
    queryFn: async ({ signal }) => await zeabur.listConfigMaps(project, { signal }),
  })

/** The restore points and the other lists fail apart; each failure is read again. */
const restoreErrors = ({ error, errors, restores }: Schemas.VolumeRestores) =>
  [error, ...errors, ...restores.map((restore) => restore.logError)].filter((e) => !!e)

export const volumeRestoresQuery = (project: string, claim: string) =>
  queryOptions({
    queryKey: ["project", project, "volume-restores", claim],
    queryFn: async ({ signal }) => await zeabur.getVolumeRestores(project, claim, { signal }),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.restores.some((restore) => restore.outcome === "running"),
        query.state.data && restoreErrors(query.state.data),
      ),
  })

/** The disks on the backups page share K8up's lists and the project's StatefulSets. */
export const projectVolumeRestoresQuery = (project: string, claims: string[]) =>
  queryOptions({
    queryKey: ["project", project, "volume-restores", claims],
    enabled: claims.length > 0,
    queryFn: async ({ signal }) => {
      const reads = objectLists(claims).map((names) =>
        zeabur.listVolumeRestores(project, { claims: names }, { signal }),
      )
      return (await Promise.all(reads)).flatMap(({ items }) => items)
    },
    select: (items) => new Map(items.map(({ claim, read }) => [claim, read])),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.some(({ read }) =>
          read.restores.some((restore) => restore.outcome === "running"),
        ),
        query.state.data?.flatMap(({ read }) => restoreErrors(read)),
      ),
  })

/** Read only while the form of a restore over the disk is open. */
export const volumeUsersQuery = (project: string, claim: string) =>
  queryOptions({
    queryKey: ["project", project, "volume-users", claim],
    queryFn: async ({ signal }) => await zeabur.getVolumeUsers(project, claim, { signal }),
    staleTime: 0,
    refetchInterval: POLL,
  })

export const debugQuery = (project: string, pod: string, container: string | undefined) =>
  queryOptions({
    queryKey: ["project", project, "debug", pod, container],
    queryFn: async ({ signal }) =>
      await zeabur.getDebugContainer(project, pod, { container }, { signal }),
    staleTime: 0,
  })

export const toolsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "tools"],
    queryFn: async ({ signal }) => await zeabur.listToolsPods(project, { signal }),
    refetchInterval: CLUSTER_POLL,
    retry: false,
  })

export interface LogOptions {
  container?: string
  tailLines: number
  previous: boolean
  timestamps: boolean
}

export const logsQuery = (project: string, pod: string, options: LogOptions) =>
  queryOptions({
    queryKey: ["project", project, "logs", pod, options],
    queryFn: async ({ signal }) =>
      await zeabur.getPodLogs(
        project,
        pod,
        {
          container: options.container || undefined,
          tailLines: options.tailLines,
          previous: options.previous || undefined,
          timestamps: options.timestamps || undefined,
        },
        { signal },
      ),
    staleTime: 0,
  })

export const CLUSTER_POLL = 30_000

export const nodesQuery = queryOptions({
  queryKey: ["cluster", "nodes"],
  queryFn: async ({ signal }) => await zeabur.listNodes({ signal }),
  refetchInterval: CLUSTER_POLL,
  // Home and Cluster wait on these reads while they are pending; a refused read retried on every
  // mount would unmount the section that mounted it, again and again. The poll still retries.
  retryOnMount: false,
})

/** The templates of Zeabur Catalog that Zeabur offers, with whether the cluster serves the
 * components each one needs. */
export const templatesQuery = queryOptions({
  queryKey: ["cluster", "templates"],
  queryFn: async ({ signal }) => await zeabur.listTemplates({ signal }),
})

export const templateReadmeQuery = (template: string, language: zeabur.ReadmeLanguage) =>
  queryOptions({
    queryKey: ["cluster", "templates", template, "readme", language],
    queryFn: async ({ signal }) =>
      await zeabur.getTemplateReadme(template, { language }, { signal }),
    staleTime: Infinity,
  })

export const clusterUsageQuery = queryOptions({
  queryKey: ["cluster", "usage"],
  queryFn: async ({ signal }) => await zeabur.getClusterUsage({ signal }),
  refetchInterval: CLUSTER_POLL,
  retryOnMount: false,
})

export const clusterHealthQuery = queryOptions({
  queryKey: ["cluster", "health"],
  queryFn: async ({ signal }) => await zeabur.getClusterHealth({ signal }),
  refetchInterval: CLUSTER_POLL,
  retryOnMount: false,
})

/** The cluster's events, read when the page opens and when the person asks again. */
export const clusterEventsQuery = ({
  type,
  q,
  ...filters
}: {
  /** Absent: warnings only. */
  type?: "all"
  namespace?: string
  kind?: string
  q?: string
}) => {
  const params = { ...filters, type: type === "all" ? undefined : "warning", text: q, limit: 500 }
  return queryOptions({
    queryKey: ["cluster", "events", params],
    queryFn: async ({ signal }) => await zeabur.listClusterEvents(params, { signal }),
    placeholderData: keepPreviousData,
    retryOnMount: false,
  })
}

export const upgradesQuery = queryOptions({
  queryKey: ["cluster", "upgrades"],
  queryFn: async ({ signal }) => await zeabur.getUpgrades({ signal }),
  staleTime: 5 * 60_000,
  retryOnMount: false,
})

/** How often an open page reads the running version again, so an upgrade or a changed
 * `updateCheck` reaches it without a reload. */
export const ZEABUR_EVERY = 60 * 60_000

export const zeaburQuery = queryOptions({
  queryKey: ["cluster", "zeabur"],
  queryFn: async ({ signal }) => await zeabur.getZeabur({ signal }),
  staleTime: ZEABUR_EVERY,
  refetchInterval: ZEABUR_EVERY,
  retryOnMount: false,
})

/** How often a page left open asks whether a newer Zeabur is out. */
const UPGRADE_EVERY = 60 * 60_000

/** Whether a newer Zeabur is out. A page asks the server when it opens, and again every hour
 * while it stays open. The server asks GitHub at most once an hour. */
export const upgradeQuery = (enabled: boolean) =>
  queryOptions({
    queryKey: ["cluster", "zeabur", "upgrade"],
    queryFn: ({ signal }) => zeabur.getZeaburUpgrade({ signal }),
    enabled,
    staleTime: UPGRADE_EVERY,
    refetchInterval: UPGRADE_EVERY,
    retry: false,
  })

export const clusterQuery = queryOptions({
  queryKey: ["cluster"],
  queryFn: async ({ signal }) => await zeabur.getCluster({ signal }),
  staleTime: 60_000,
  // The banner waits on this read; when the cluster is away it polls every 15 s anyway.
  retry: 1,
  retryOnMount: false,
})

export const capabilitiesQuery = queryOptions({
  queryKey: ["cluster", "capabilities"],
  queryFn: async ({ signal }) => await zeabur.listCapabilities({ signal }),
  staleTime: 60_000,
  retryOnMount: false,
})

/** Whether the installed components serve. */
export const componentHealthQuery = queryOptions({
  queryKey: ["cluster", "component-health"],
  queryFn: async ({ signal }) => await zeabur.listComponentHealth({ signal }),
  refetchInterval: CLUSTER_POLL,
})

/** What a component installs or removes, step by step. A form asks for it once. */
export const componentPlanQuery = (
  id: string,
  request: Pick<Schemas.ComponentRequest, "action" | "takeOver">,
) =>
  queryOptions({
    queryKey: ["cluster", "component-plan", id, request],
    queryFn: ({ signal }) => zeabur.planComponent(id, request, { signal }),
    ...reviewOnce,
  })

/** Whom CrowdSec blocks and whether it works. Each read runs commands in its Pods, so it is read
 * once per visit and not again on its own. */
export const crowdSecQuery = queryOptions({
  queryKey: ["cluster", "crowdsec"],
  queryFn: ({ signal }) => zeabur.getCrowdSec({ signal }),
  retryOnMount: false,
})

/** What in the projects uses an installed component. */
export const componentUsersQuery = (id: string) =>
  queryOptions({
    queryKey: ["cluster", "component-users", id],
    queryFn: ({ signal }) => zeabur.listComponentUsers(id, { signal }),
    retryOnMount: false,
  })

/** A repository address as Zeabur Builder reads it; `422` for one it does not take. */
/** The project's Secrets by name and the names of their keys. */
export const secretKeysQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "secret-keys"],
    queryFn: async ({ signal }) => await zeabur.listSecretKeys(project, { signal }),
  })

export const gitRepositoryQuery = (url: string) =>
  queryOptions({
    queryKey: ["git-repository", url],
    queryFn: async ({ signal }) => await zeabur.inspectGitRepository({ url }, { signal }),
    staleTime: Infinity,
  })

/** The Zeabur Catalog release Zeabur reads its components from. */
export const catalogQuery = queryOptions({
  queryKey: ["cluster", "catalog"],
  queryFn: async ({ signal }) => await zeabur.getCatalog({ signal }),
  staleTime: 60_000,
})

export const configReloadQuery = queryOptions({
  queryKey: ["cluster", "config-reload"],
  queryFn: async ({ signal }) => await zeabur.getConfigReload({ signal }),
  staleTime: 60_000,
  retryOnMount: false,
})

export const projectGapsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "gaps"],
    queryFn: async ({ signal }) => await zeabur.listProjectGaps(project, { signal }),
    staleTime: 60_000,
  })

export const clusterGapsQuery = queryOptions({
  queryKey: ["cluster", "gaps"],
  queryFn: async ({ signal }) => await zeabur.listClusterGaps({ signal }),
  staleTime: 60_000,
})

/** Reads the servers again, and the suggestions that count them. */
export const refreshNodes = () =>
  Promise.all([refresh(nodesQuery), refresh(clusterGapsQuery, true)])

/** The policy that lets only a store's own components and Zeabur reach it; writes nothing. */
export const storeFencePlanQuery = (name: string) =>
  queryOptions({
    queryKey: [...clusterGapsQuery.queryKey, "fence", name],
    queryFn: async ({ signal }) => await zeabur.planStoreFence(name, { signal }),
    ...reviewOnce,
  })

export async function applyStoreFence(name: string, plan: Schemas.StoreFencePlan) {
  return await zeabur.applyStoreFence(name, { writes: plan.writes })
}

export const buildPermissionsPlanQuery = queryOptions({
  queryKey: [...clusterGapsQuery.queryKey, "build-permissions"],
  queryFn: async ({ signal }) => await zeabur.planBuildPermissions({ signal }),
  ...reviewOnce,
})

export async function applyBuildPermissions(plan: Schemas.BuildPermissionsPlan) {
  return await zeabur.applyBuildPermissions({ writes: plan.writes })
}

export const clusterBackupsQuery = queryOptions({
  queryKey: ["cluster", "backups"],
  queryFn: async ({ signal }) => await zeabur.getClusterBackups({ signal }),
  refetchOnWindowFocus: "always",
  refetchInterval: ({ state: { data } }) =>
    !!data &&
    [data.backups, data.restores].some(
      (list) => "items" in list && list.items.some((run) => run.outcome === "running"),
    ) &&
    CLUSTER_POLL,
  retryOnMount: false,
})

/** Every project as the backups hold it. */
export const backupProjectsQuery = queryOptions({
  queryKey: ["cluster", "backups", "projects"],
  queryFn: async ({ signal }) => await zeabur.listClusterBackupProjects({ signal }),
  refetchOnWindowFocus: "always",
  refetchInterval: (query) => !!query.state.data?.running && 60_000,
})

export const clusterBackupsPlanQuery = (request: Schemas.BackupsPlanRequest) =>
  queryOptions({
    queryKey: ["cluster-backups-plan", request],
    queryFn: async ({ signal }) => await zeabur.planClusterBackups(request, { signal }),
    ...reviewOnce,
  })

/** The projects a backup holds that no longer exist; reading them downloads the backup's lists. */
/** The projects only the backups still hold; reading them downloads from the location. */
export const deletedBackupProjectsQuery = queryOptions({
  queryKey: ["cluster", "backups", "deleted-projects"],
  queryFn: async ({ signal }) => await zeabur.listDeletedBackupProjects({ signal }),
  retry: false,
  staleTime: 60_000,
})

/** The projects one backup of the history can bring back. */
export const backupHoldsQuery = (backup: string) =>
  queryOptions({
    queryKey: ["cluster", "backups", "holds", backup],
    queryFn: async ({ signal }) => await zeabur.listProjectsOfClusterBackup(backup, { signal }),
    retry: false,
    staleTime: 60_000,
  })

export async function applyClusterBackups(body: Schemas.BackupsApply) {
  return await zeabur.applyClusterBackups(body)
}

export const s3DestinationsQuery = queryOptions({
  queryKey: ["cluster", "s3-destinations"],
  queryFn: async ({ signal }) => await zeabur.getS3Destinations({ signal }),
  retryOnMount: false,
})

/** What a change to the S3 destinations writes; writes nothing. */
export const s3DestinationsPlanQuery = (request: Schemas.S3DestinationsPlanRequest) =>
  queryOptions({
    queryKey: ["s3-destinations-plan", request],
    queryFn: async ({ signal }) => await zeabur.planS3Destinations(request, { signal }),
    ...reviewOnce,
  })

export const clusterIssuersQuery = queryOptions({
  queryKey: ["cluster", "issuers"],
  queryFn: async ({ signal }) => await zeabur.getClusterIssuers({ signal }),
  retryOnMount: false,
})

/** The Gateways a project's new HTTPRoute can attach to; `readable` is false when the person may
 * not list the cluster's Gateways. */
export const projectGatewaysQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "gateways"],
    queryFn: async ({ signal }) => await zeabur.listProjectGateways(project, { signal }),
    retry: false,
  })

/** The dates of the certificate in a project's `kubernetes.io/tls` Secret; never its key. */
export const certificateDatesQuery = (project: string, secret: string) =>
  queryOptions({
    queryKey: ["project", project, "certificate", secret],
    queryFn: async ({ signal }) => await zeabur.getCertificateDates(project, secret, { signal }),
    retry: false,
  })

/** Where alerts go: a project's channels, or the cluster's when `project` is absent. */
export const notificationsQuery = (project?: string) =>
  queryOptions({
    queryKey: project ? ["project", project, "notifications"] : ["cluster", "notifications"],
    queryFn: async ({ signal }) =>
      project
        ? await zeabur.getProjectNotifications(project, { signal })
        : await zeabur.getClusterNotifications({ signal }),
    refetchInterval: CLUSTER_POLL,
    retryOnMount: false,
  })

/** What adding, changing, testing or removing a channel writes, and the token; writes nothing. */
export const notificationsPlanQuery = (
  project: string | undefined,
  request: Schemas.NotificationsPlanRequest,
) =>
  queryOptions({
    queryKey: [...notificationsQuery(project).queryKey, "plan", request],
    queryFn: async ({ signal }) =>
      project
        ? await zeabur.planProjectNotifications(project, request, { signal })
        : await zeabur.planClusterNotifications(request, { signal }),
    ...reviewOnce,
  })

export async function applyNotifications(
  project: string | undefined,
  body: Schemas.NotificationsApply,
) {
  return project
    ? await zeabur.applyProjectNotifications(project, body)
    : await zeabur.applyClusterNotifications(body)
}

/** What stopping or resuming scheduling does to a node; writes nothing. */
export const nodeMaintenancePlanQuery = (node: string, action: Schemas.NodeAction) =>
  queryOptions({
    queryKey: ["node-maintenance-plan", node, action],
    queryFn: async ({ signal }) => await zeabur.planNodeMaintenance(node, { action }, { signal }),
    ...reviewOnce,
  })

/** What is on `node`, and during its maintenance what waits for a server. */
export const nodeDrainQuery = (node: string) =>
  queryOptions({
    queryKey: ["cluster", "node-drain", node],
    queryFn: async ({ signal }) => await zeabur.getNodeDrain(node, { signal }),
    refetchInterval: CLUSTER_POLL,
  })

export async function applyNodeMaintenance(node: string, body: Schemas.MaintenanceApply) {
  return await zeabur.applyNodeMaintenance(node, body)
}

/** `kinds` are `<group>/<resource>` (`core` for the core group); `all` reads every kind controllers
 * do not generate. */
export interface ObjectsRead {
  kinds?: string[]
  all?: boolean
  /** Only objects with this label, `<key>=<value>`. */
  label?: string
}

export const objectsQuery = (project: string, read: ObjectsRead = {}) =>
  queryOptions({
    queryKey: [
      "project",
      project,
      "objects",
      read.all ? "*" : (read.kinds ?? []).join(","),
      ...(read.label ? [read.label] : []),
    ],
    queryFn: async ({ signal }) =>
      await zeabur.listObjects(
        project,
        {
          kinds: read.kinds?.length ? read.kinds.join(",") : undefined,
          all: read.all ? true : undefined,
          label: read.label,
        },
        { signal },
      ),
    staleTime: 45_000,
  })

/** Where each object of the project belongs; Other resources carry their printer columns. */
export const placementQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "objects", "placement"],
    queryFn: async ({ signal }) => await zeabur.getProjectPlacement(project, { signal }),
    staleTime: 45_000,
  })

/** How the cluster describes a kind: it changes only when the cluster or the kind's operator is
 * upgraded. */
export const kindSchemaQuery = (apiVersion: string, kind: string) => {
  const [version = "", group = "core"] = apiVersion.split("/").toReversed()
  return queryOptions({
    queryKey: ["kind-schema", apiVersion, kind],
    queryFn: async ({ signal }) => await zeabur.getKindSchema(group, version, kind, { signal }),
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  })
}

/** The kinds the person may create in the project, and the cluster-scoped ones Create refuses. */
export const creatableQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "creatable"],
    queryFn: async ({ signal }) => await zeabur.listCreatable(project, { signal }),
    staleTime: 5 * 60_000,
  })

/** An empty group is the core group. */
export interface ObjectAddress {
  group: string
  version: string
  resource: string
  name: string
}

export const objectQuery = (
  project: string,
  address: ObjectAddress,
  { poll = false }: PollOptions = {},
) =>
  queryOptions({
    queryKey: ["project", project, "object", address],
    queryFn: async ({ signal }) =>
      await zeabur.getObject(
        project,
        address.group || "core",
        address.version,
        address.resource,
        address.name,
        { signal },
      ),
    staleTime: 0,
    refetchInterval: poll ? POLL : false,
  })

/** `kind` is the object's kind (`Deployment`), as events name what they are about. */
export const objectEventsQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    ...eventsAboutQuery(project, [`${kind}/${name}`]),
    refetchInterval: POLL,
  })

/** Under the project's key, so an applied plan (a rollback) refreshes them. */
export const releasesQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "releases", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.listServiceReleases(project, kind.toLowerCase(), name, { signal }),
  })

/** Each domain and private address of a service, followed hop by hop. */
export const traceQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "trace", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.traceService(project, kind.toLowerCase(), name, { signal }),
    // A new domain works once its DNS record and its certificate are there; no object tells.
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.routes.some((r) => r.status !== "ok"),
        [],
        15_000,
      ),
  })

/** What is known of a failure whose cause is not. */
export const serviceFailureQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "failure", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceFailure(project, kind.toLowerCase(), name, { signal }),
    refetchInterval: (query) => soon(query, true),
  })

/** How far the current rollout has come; polled while it moves. */
export const rolloutQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "rollout", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceRollout(project, kind.toLowerCase(), name, { signal }),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.status === "progressing" ||
          query.state.data?.status === "waitsForDeletion",
        [],
        2_000,
      ),
  })

/** A CronJob's runs, newest first; polled faster while one runs. Else only the schedule starts one. */
export const taskRunsQuery = (project: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "runs", name],
    queryFn: async ({ signal }) => await zeabur.listTaskRuns(project, "cronjob", name, { signal }),
    refetchInterval: (query) =>
      query.state.data?.runs.some((r) => r.status === "running") ? 3_000 : SLOW_POLL,
  })

export const serviceTimelineQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "timeline", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceTimeline(project, kind.toLowerCase(), name, { signal }),
    refetchInterval: (query) => soon(query),
  })

export const projectTimelineQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "timeline"],
    queryFn: async ({ signal }) => await zeabur.getProjectTimeline(project, undefined, { signal }),
    refetchInterval: (query) => soon(query),
  })

/** What people and tools changed in the project, or in one workload of it ("Deployment/web"). */
export const projectChangesQuery = (project: string, workload?: string) =>
  queryOptions({
    queryKey: ["project", project, "timeline", "changes", workload],
    queryFn: async ({ signal }) =>
      await zeabur.getProjectTimeline(project, { changes: true, workload }, { signal }),
    refetchInterval: (query) => soon(query),
  })

/** A service's problems, trace, events and previous logs as one text, read when it is copied. */
export const evidenceQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "evidence", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceEvidence(project, kind.toLowerCase(), name, { signal }),
    staleTime: 0,
  })

/** What is wrong in a project: each cause once, ranked by the server. */
export const projectProblemsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "problems"],
    queryFn: async ({ signal }) => await zeabur.listProjectProblems(project, { signal }),
    refetchInterval: (query) => soon(query, false, query.state.data?.errors),
  })

/** Every disk of the cluster, whose it is, where and how full. The server reads the whole cluster
 * for it, so it is read when the page opens and when the person comes back to the tab, not on a
 * timer. */
export const clusterDisksQuery = queryOptions({
  queryKey: ["cluster", "disks"],
  queryFn: async ({ signal }) => await zeabur.listClusterDisks({ signal }),
  staleTime: 30_000,
  refetchOnWindowFocus: true,
})

/** What is wrong in the cluster and in every project the person may read. The server reads every
 * project for it, so it is read when the page opens and when the person comes back to the tab, not
 * on a timer. */
export const clusterProblemsQuery = queryOptions({
  queryKey: ["cluster", "problems"],
  queryFn: async ({ signal }) => await zeabur.listClusterProblems({ signal }),
  refetchOnWindowFocus: "always",
})

/** Only an unready server or one with a reported problem can have affected services. */
export const serverProblemsQuery = (node: Pick<Schemas.NodeView, "conditions">, problem: boolean) =>
  queryOptions({
    ...clusterProblemsQuery,
    enabled:
      problem || node.conditions.find((condition) => condition.type === "Ready")?.status !== "True",
  })

/** Same origin, so EventSource sends the cookie. */
export function followUrl(project: string, pod: string, options: LogOptions): string {
  return zeabur.getFollowPodLogsUrl(project, pod, {
    tailLines: options.tailLines,
    container: options.container || undefined,
    previous: options.previous || undefined,
    timestamps: options.timestamps || undefined,
  })
}

export const buildsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "builds"],
    queryFn: async ({ signal }) => await zeabur.getProjectBuilds(project, { signal }),
    refetchInterval: (query) => soon(query, query.state.data?.building),
  })

/** `phase` is in the key, so a run that finishes between two polls reads its final phases once. */
export const buildPhasesQuery = (
  project: string,
  run: string,
  phase: string | null | undefined,
  finished: boolean,
) =>
  queryOptions({
    queryKey: ["project", project, "builds", run, "phases", phase],
    queryFn: async ({ signal }) => await zeabur.getBuildRunPhases(project, run, { signal }),
    refetchInterval: (query) => !finished && soon(query, true, [], 3_000),
  })

export const backupsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "backups"],
    queryFn: async ({ signal }) => await zeabur.getProjectBackups(project, { signal }),
    refetchInterval: (query) =>
      soon(
        query,
        query.state.data?.coverage.some((c) => c.points.some((run) => run.outcome === "running")),
      ),
  })

const SCAN_POLL_MS = 120_000

/** A scan runs when an image changes, and about once a day after that. It takes minutes. */
export const serviceVulnerabilitiesQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "vulnerabilities", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceVulnerabilities(project, kind, name, { signal }),
    staleTime: 60_000,
    refetchInterval: SCAN_POLL_MS,
  })

/** The scans and the alerts of every service. The page of one service polls its alerts sooner. */
export const clusterSecurityQuery = queryOptions({
  queryKey: ["cluster", "security"],
  queryFn: async ({ signal }) => await zeabur.getClusterSecurity({ signal }),
  staleTime: 60_000,
})

export const projectAlertsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "alerts"],
    queryFn: async ({ signal }) => await zeabur.getProjectAlerts(project, { signal }),
    refetchInterval: (query) => soon(query),
  })

export const clusterAlertsQuery = queryOptions({
  queryKey: ["cluster", "alerts"],
  queryFn: async ({ signal }) => await zeabur.getClusterAlerts({ signal }),
  refetchInterval: CLUSTER_POLL,
})

/** A project's databases with their backups and restores, for the page of a database and the backup
 * screens. A page that only lists them reads `databasesQuery`. */
export const databaseBackupsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "databases"],
    queryFn: async ({ signal }) => await zeabur.getProjectDatabases(project, { signal }),
    refetchInterval: (query) =>
      pace(project, query, starting(query.state.data?.items), query.state.data?.errors),
  })

/** The services that read one database. */
export const databaseReadersQuery = (
  project: string,
  { engine, name }: Pick<Schemas.Database, "engine" | "name">,
) =>
  queryOptions({
    queryKey: ["project", project, "database-readers", engine, name],
    queryFn: async ({ signal }) =>
      await zeabur.getDatabaseReaders(project, engine, name, { signal }),
  })

export const networkPresetsQuery = (project: string, service: string) =>
  queryOptions({
    queryKey: ["project", project, "network-presets", service],
    queryFn: async ({ signal }) =>
      await zeabur.listNetworkPolicyPresets(project, { service }, { signal }),
    staleTime: 60_000,
  })

/** The role and the commands that give the person the right to change a project's namespace. */
export const namespaceAccessQuery = (project: string, manage: boolean) =>
  queryOptions({
    queryKey: ["project", project, "namespace-access", manage],
    queryFn: async ({ signal }) =>
      await zeabur.getNamespaceAccessRequest(project, { manage }, { signal }),
    staleTime: 60_000,
  })

export const usageQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "usage"],
    queryFn: async ({ signal }) => await zeabur.getProjectUsage(project, { signal }),
    refetchInterval: 15_000,
  })

/** The current uptime checks of the visible domains. */
export const uptimeQuery = (project: string, url: string[], shown: boolean) =>
  queryOptions({
    enabled: shown,
    queryKey: ["project", project, "uptime", url],
    queryFn: async ({ signal }) => await zeabur.getProjectUptime(project, { url }, { signal }),
    // One check a minute.
    staleTime: 60_000,
    refetchInterval: 60_000,
  })

/** What the regular check of one URL measured over a range. */
export const uptimeHistoryQuery = (
  project: string,
  url: string,
  range: "24h" | "7d",
  shown: boolean,
) =>
  queryOptions({
    enabled: shown,
    queryKey: ["project", project, "uptime-history", url, range],
    queryFn: async ({ signal }) =>
      await zeabur.getDomainUptimeHistory(project, { url, range }, { signal }),
    staleTime: 60_000,
    refetchInterval: 60_000,
    placeholderData: keepPreviousData,
  })

/** The address the ingress sees this browser come from. */
export const clientAddressQuery = queryOptions({
  queryKey: ["client-address"],
  queryFn: async ({ signal }) => await zeabur.getClientAddress({ signal }),
  staleTime: 60_000,
})

export const recommendationsQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "recommendations"],
    queryFn: async ({ signal }) => await zeabur.getProjectRecommendations(project, { signal }),
    staleTime: 60_000,
    // The recommender writes its first suggestion a while after an autoscaler is created.
    refetchInterval: (query) =>
      query.state.data?.measured.some((m) => m.containers.length === 0) ? 60_000 : false,
  })

/** How KEDA scales the project's services. */
export const scalingQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "scaling"],
    queryFn: async ({ signal }) => await zeabur.getProjectScaling(project, { signal }),
    staleTime: 60_000,
    // KEDA answers a new rule after a moment, and a rule becomes active on its own.
    refetchInterval: (query) => (query.state.data?.items.length ? 60_000 : false),
  })

/** The StorageClasses a new volume can use, and what each claim of the project is on. */
export const storageQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "storage"],
    queryFn: async ({ signal }) => await zeabur.getProjectStorage(project, { signal }),
    staleTime: 30_000,
  })

/** How full the project's volumes are; each read asks the kubelets of the nodes they are on. */
export const volumesQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "volumes"],
    queryFn: async ({ signal }) => await zeabur.getVolumeUsage(project, { signal }),
    refetchInterval: 60_000,
  })

export const historyQuery = (
  project: string,
  kind: string,
  name: string,
  range: Schemas.PrometheusRange,
) =>
  queryOptions({
    queryKey: ["project", project, "history", kind, name, range],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceMetrics(project, kind.toLowerCase(), name, { range }, { signal }),
    staleTime: range === "1h" ? 10_000 : 5 * 60_000,
    refetchInterval: range === "1h" ? 30_000 : 5 * 60_000,
  })

export const requestsQuery = (
  project: string,
  kind: string,
  name: string,
  range: Schemas.PrometheusRange,
) =>
  queryOptions({
    queryKey: ["project", project, "requests", kind, name, range],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceRequests(project, kind.toLowerCase(), name, { range }, { signal }),
    staleTime: range === "1h" ? 10_000 : 5 * 60_000,
    refetchInterval: range === "1h" ? 30_000 : false,
  })

/** One request to the service's public address. It opens someone's site, so it is not repeated. */
export const siteResponseQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "response", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceResponse(project, kind.toLowerCase(), name, { signal }),
    staleTime: 60_000,
    retry: false,
  })

/** The attacks on the project's hosts. The read runs a command in a Pod and can take seconds. */
export const projectAttacksQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "attacks"],
    queryFn: async ({ signal }) => await zeabur.getProjectAttacks(project, { signal }),
    staleTime: 5 * 60_000,
    retry: false,
  })

/** The requests Traefik sent to a service, one by one. Read again only when asked, so the list does
 * not move while someone reads it. */
export const requestLogQuery = (
  project: string,
  kind: string,
  name: string,
  params: Schemas.GetServiceRequestLogParams,
) =>
  queryOptions({
    queryKey: ["project", project, "request-log", kind, name, params],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceRequestLog(project, kind.toLowerCase(), name, params, { signal }),
    staleTime: 10_000,
    refetchOnWindowFocus: false,
  })

export const logHistoryQuery = (
  project: string,
  kind: string,
  name: string,
  time: { range: Schemas.PrometheusRange } | { from: string; to: string },
  container: string | undefined,
) =>
  queryOptions({
    queryKey: ["project", project, "log-history", kind, name, time, container],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceLogHistory(
        project,
        kind.toLowerCase(),
        name,
        { ...time, container },
        { signal },
      ),
    staleTime: 10_000,
  })

export const clusterNameQuery = queryOptions({
  queryKey: ["settings", "cluster-name"],
  queryFn: async ({ signal }) => await zeabur.getClusterName({ signal }),
})

export const domainsQuery = queryOptions({
  queryKey: ["settings", "domains"],
  queryFn: async ({ signal }) => await zeabur.getDomains({ signal }),
})

export const publicAddressesQuery = queryOptions({
  queryKey: ["settings", "public-addresses"],
  queryFn: async ({ signal }) => await zeabur.getPublicAddresses({ signal }),
})

export const signInSettingQuery = queryOptions({
  queryKey: ["settings", "sign-in"],
  queryFn: async ({ signal }) => await zeabur.getSignInSetting({ signal }),
})

export const metricsStoreQuery = queryOptions({
  queryKey: ["settings", "metrics-store"],
  queryFn: async ({ signal }) => await zeabur.getMetricsStore({ signal }),
})

/** What an image declares (its ports, its user), read from its registry; `unreadable` says why
 * not. A `POST`, since it may carry registry credentials. */
/** `turn` tells requests apart in the key, which the cache keeps, so the login stays out of it. */
export const imageInspectionQuery = (project: string, body: Schemas.InspectRequest, turn: number) =>
  queryOptions({
    queryKey: ["project", project, "image", body.image, turn],
    queryFn: async ({ signal }) => await zeabur.inspectImage(project, body, { signal }),
    staleTime: 5 * 60_000,
    gcTime: 0,
    retry: false,
  })

/** The image's own command, read with the first of the pull secrets, or none, that opens it; `null`
 * when none does. */
export const imageCommandQuery = (project: string, image: string, secrets: readonly string[]) =>
  queryOptions({
    queryKey: ["project", project, "image-command", image, secrets],
    queryFn: async ({ signal }) => {
      const pulls = secrets.map((name) => ({ type: "secret" as const, name }))
      for (const pull of [...pulls, undefined]) {
        const read = await zeabur.inspectImage(project, { image, pull }, { signal })
        if (!read.unreadable) return { entrypoint: read.entrypoint, cmd: read.cmd }
      }
      return null
    },
    staleTime: 5 * 60_000,
    retry: false,
  })

/** A Compose file as the services it describes. Kept only while its form is open, as the files may
 * hold passwords. */
export const composeConversionQuery = (project: string, body: Schemas.ComposeRequest) =>
  queryOptions({
    queryKey: ["compose", project, body],
    queryFn: async ({ signal }) => await zeabur.convertCompose(project, body, { signal }),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  })

/** Whether a public repository's folder has a `Dockerfile` and the ports it declares; no
 * `dockerfile` in the answer when the server could not look. A `POST`, since an address may hold a
 * token. */
export const sourceInspectionQuery = (project: string, body: Schemas.InspectSourceRequest) =>
  queryOptions({
    queryKey: ["project", project, "git-source", body],
    queryFn: async ({ signal }) => await zeabur.inspectGitSource(project, body, { signal }),
    staleTime: 5 * 60_000,
    retry: false,
  })

/** The role to ask an administrator for so a cluster page may list what it reads. `warning` opens
 * the YAML as comments when the role reads Secrets. */
export const clusterRoleQuery = (role: Schemas.ClusterRole, warning: string) =>
  queryOptions({
    queryKey: ["cluster", "role", role, warning],
    queryFn: async ({ signal }) =>
      await zeabur.getClusterRoleRequest(role, { warning }, { signal }),
    staleTime: Infinity,
  })

/** The role to ask an administrator for so the person may open a terminal in the project. */
export const terminalAccessQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "terminal-access"],
    queryFn: async ({ signal }) => await zeabur.getTerminalAccessRequest(project, { signal }),
    staleTime: Infinity,
  })

export const objectStorageQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "object-storage"],
    queryFn: async ({ signal }) => await zeabur.getProjectObjectStorage(project, { signal }),
    refetchInterval: (query) =>
      soon(query, starting(query.state.data?.items), query.state.data?.errors),
  })
