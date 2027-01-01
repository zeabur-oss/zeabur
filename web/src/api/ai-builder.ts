// The cluster's AI builder (`/api/v1/cluster/ai-builder`) and whether a project can use it
// (`/api/v1/projects/{project}/ai-builder`).
import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { POLL, queryClient, reviewOnce } from "@/api/query-client"
import * as zeabur from "@/api/zeabur"

/** Read again while a removal is under way. */
export const aiBuilderQuery = queryOptions({
  queryKey: ["cluster", "ai-builder"],
  queryFn: async ({ signal }) => await zeabur.getAiBuilder({ signal }),
  retryOnMount: false,
  refetchInterval: ({ state: { data } }) =>
    data && data.canRemove && !data.canChange ? POLL : false,
})

export const projectAiBuilderQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "ai-builder"],
    queryFn: async ({ signal }) => await zeabur.getProjectAiBuilder(project, { signal }),
  })

/** What removing the settings does; writes nothing. */
export const aiRemovalPlanQuery = queryOptions({
  queryKey: ["cluster", "ai-builder", "removal"],
  queryFn: async ({ signal }) => await zeabur.planAiBuilder({ op: "remove" }, { signal }),
  ...reviewOnce,
  refetchOnWindowFocus: false,
})

export async function refreshAiBuilder() {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: aiBuilderQuery.queryKey, exact: true }),
    queryClient.invalidateQueries({
      predicate: ({ queryKey: [scope, , part] }) =>
        scope === "project" && (part === "ai-builder" || part === "builds"),
    }),
  ])
}

export type AiRequest = Schemas.AiBuilderRequest
export type AiPlan = Schemas.AiBuilderPlan
