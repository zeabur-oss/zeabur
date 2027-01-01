import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"

export const usageQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "usage"],
    queryFn: async ({ signal }) => await zeabur.getProjectUsage(project, { signal }),
    refetchInterval: 15_000,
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
