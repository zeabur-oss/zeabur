import { queryOptions } from "@tanstack/react-query"

import { reviewOnce } from "@/api/query-client"
import * as zeabur from "@/api/zeabur"

/** One node as YAML, read each time it is opened. */
export const nodeManifestQuery = (node: string) =>
  queryOptions({
    queryKey: ["cluster", "node-manifest", node],
    queryFn: async ({ signal }) => await zeabur.getNodeManifest(node, { signal }),
    ...reviewOnce,
  })
