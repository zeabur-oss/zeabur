import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"

/** What runs on a node. It reads every pod of the cluster, so no timer reads it again. */
export const nodeServicesQuery = (node: string) =>
  queryOptions({
    queryKey: ["cluster", "node-services", node],
    queryFn: async ({ signal }) => await zeabur.listNodeServices(node, { signal }),
  })
