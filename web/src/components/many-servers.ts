import { useQuery } from "@tanstack/react-query"

import { nodesQuery } from "@/api/queries"

/** Whether the cluster has two servers or more, as far as the person may read. */
export const useManyServers = () =>
  (useQuery({ ...nodesQuery, refetchInterval: false }).data?.items.length ?? 0) > 1
