import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { useEffect, useState } from "react"

import type { Schemas } from "@/api/client"
import { cached, gitRepositoryQuery } from "@/api/queries"

const SETTLE_MS = 400

export interface RepositoryReading {
  /** What the server read from the URL, the last answer while it reads; none when the URL is not a
   * repository. */
  repository?: Schemas.GitRepository
  /** The URL was typed and the server has not answered for it yet. */
  reading: boolean
  /** The request failed, after its retries: the network or the server, not the URL. */
  failure?: { error: Error; retry: () => void }
}

/** What the server says the typed repository URL names, once the URL stops changing. */
export function useGitRepository(project: string, url: string): RepositoryReading {
  const typed = url.trim()
  const [settled, setSettled] = useState(typed)
  useEffect(() => {
    const timer = setTimeout(() => setSettled(typed), SETTLE_MS)
    return () => clearTimeout(timer)
  }, [typed])
  const query = useQuery({
    ...gitRepositoryQuery(project, settled),
    enabled: settled !== "",
    placeholderData: keepPreviousData,
  })
  if (typed === "") return { reading: false }
  const waiting = settled !== typed || query.isPending || query.isPlaceholderData
  return {
    repository: query.data?.repository ?? undefined,
    reading: waiting,
    failure:
      !waiting && query.isError
        ? { error: query.error, retry: () => void query.refetch() }
        : undefined,
  }
}

/** The repository the server already read from `url`, for a value computed while the form
 * renders, as the suggested name is. */
export const readRepository =
  (project: string) =>
  (url: string): Schemas.GitRepository | undefined =>
    cached(gitRepositoryQuery(project, url.trim()))?.repository ?? undefined
