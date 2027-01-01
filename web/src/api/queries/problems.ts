import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { soon } from "@/api/query-client"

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
