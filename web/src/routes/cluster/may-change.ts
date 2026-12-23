import { useQuery } from "@tanstack/react-query"

import { clusterNameQuery, metricsStoreQuery, signInSettingQuery } from "@/api/queries"

/** Whether the person may change any of the general settings, as the access reviews say. */
export function useMayChangeSettings(): boolean {
  const name = useQuery(clusterNameQuery).data
  const signIn = useQuery(signInSettingQuery).data
  const store = useQuery(metricsStoreQuery).data
  return [name, signIn, store].some((setting) => setting?.canChange.allowed === true)
}
