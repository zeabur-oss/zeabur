import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"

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

/** Same origin, so EventSource sends the cookie. */
export function followUrl(project: string, pod: string, options: LogOptions): string {
  return zeabur.getFollowPodLogsUrl(project, pod, {
    tailLines: options.tailLines,
    container: options.container || undefined,
    previous: options.previous || undefined,
    timestamps: options.timestamps || undefined,
  })
}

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
