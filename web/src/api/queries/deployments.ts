import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"
import { SLOW_POLL, soon } from "@/api/query-client"

/** Under the project's key, so an applied plan (a rollback) refreshes them. */
export const releasesQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "releases", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.listServiceReleases(project, kind.toLowerCase(), name, { signal }),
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
