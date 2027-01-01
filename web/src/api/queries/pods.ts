import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"
import { CLUSTER_POLL } from "@/api/query-client"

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

/** The role to ask an administrator for so the person may open a terminal in the project. */
export const terminalAccessQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "terminal-access"],
    queryFn: async ({ signal }) => await zeabur.getTerminalAccessRequest(project, { signal }),
    staleTime: Infinity,
  })
