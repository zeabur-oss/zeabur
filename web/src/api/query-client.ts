import { QueryClient, type DataTag, type QueryKey } from "@tanstack/react-query"

import { ApiError, isUnreachable, type Schemas } from "@/api/client"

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

export const changed = new Map<string, number>()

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

export const POLL = 5_000

/** What moves for longer, such as a replica that never starts, is read at `SLOW_POLL`. */
const MOVES_FAST_FOR = 10 * 60_000

export const SLOW_POLL = 30_000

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

/** What changes with a project's objects, so it is read again when they changed. */
const followers = [
  "alerts",
  "backups",
  "builds",
  "events",
  "problems",
  "rollout",
  "timeline",
  "trace",
  "usage",
  "volume-restores",
]

/** Reads again, of what a page shows, all that changes with the project's objects. The backups of
 * its databases are left out when it is they that changed: an answer can differ from the one before
 * by its time alone. */
export const refreshFollowers = (project: string, databasesChanged: boolean) => {
  const names = new Set<unknown>(databasesChanged ? followers : [...followers, "databases"])
  return queryClient.invalidateQueries(
    {
      queryKey: ["project", project],
      predicate: (query) => names.has(query.queryKey[2]),
    },
    { cancelRefetch: false },
  )
}

export const CLUSTER_POLL = 30_000
