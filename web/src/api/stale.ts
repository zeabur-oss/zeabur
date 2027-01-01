import { useSyncExternalStore } from "react"

import { reading } from "@/api/client"
import { queryClient } from "@/api/query-client"

/** A query on the page that failed after it once worked, so its data is old. */
const isStale = (query: ReturnType<typeof queries.getAll>[number]): boolean => {
  const read = reading<unknown>(query.state)
  return query.isActive() && read.state === "known" && read.stale
}

const queries = queryClient.getQueryCache()

/** When the oldest of the old data on the page was read; 0 while all of it is current. */
const staleSince = (): number => {
  const read = queries.findAll({ predicate: isStale }).map((query) => query.state.dataUpdatedAt)
  return read.length > 0 ? Math.min(...read) : 0
}

export const useStaleSince = () =>
  useSyncExternalStore((onChange) => queries.subscribe(onChange), staleSince, staleSince)

export const refetchStale = () => queryClient.refetchQueries({ predicate: isStale })
