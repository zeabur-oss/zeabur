// Root shells on nodes (`/api/v1/cluster/node-shells`), for cluster administrators.
import { queryOptions } from "@tanstack/react-query"

import { type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { refresh, reviewOnce } from "@/api/queries"

export type NodeShell = Schemas.NodeShellView
export type NodeShells = Schemas.NodeShells
export type NodeShellPlan = Schemas.NodeShellPlan
export type NodeShellRequest = Schemas.NodeShellPlanRequest

export const nodeShellsQuery = queryOptions({
  queryKey: ["cluster", "node-shells"],
  queryFn: async ({ signal }) => await zeabur.getNodeShells({ signal }),
  refetchInterval: (query) =>
    query.state.data?.shells.some((shell) => shell.phase === "starting") ? 1500 : 15_000,
  refetchIntervalInBackground: false,
  retry: false,
})

export function refreshNodeShells() {
  void refresh(nodeShellsQuery)
}

/** Writes nothing. */
export const nodeShellPlanQuery = (request: NodeShellRequest) =>
  queryOptions({
    queryKey: ["node-shell-plan", request],
    queryFn: async ({ signal }) => await zeabur.planNodeShell(request, { signal }),
    ...reviewOnce,
  })

/** Starts a shell on the node, or finds `current` still there. A change to the namespace the shells
 * run in is not made: it is a person's to review, in a plan of its own. */
export async function startNodeShell(
  node: string,
  current: string | undefined,
): Promise<{ pod: string } | { review: true }> {
  if (current) {
    const { shells } = await zeabur.getNodeShells()
    if (shells.some((shell) => shell.name === current && shell.phase !== "ended"))
      return { pod: current }
  }
  const { writes } = await zeabur.planNodeShell({ op: "open", node })
  if (writes.some(({ write }) => write.type !== "create")) return { review: true }
  return await zeabur.applyNodeShell({ writes })
}

export async function applyNodeShell(writes: Schemas.ClusterWrite[]) {
  return await zeabur.applyNodeShell({ writes })
}
