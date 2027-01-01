import { useQuery } from "@tanstack/react-query"
import { useEffect, useState } from "react"

import { ApiError } from "@/api/client"
import { gitRepositoryQuery } from "@/api/queries/create"
import { namesLogin, urlProblem } from "@/model/git-service"

const SETTLE_MS = 300

/** The repository `url` names, as the server reads it once the address stops changing; the
 * address the form opens with is read at once. */
export function useGitRepository(url: string) {
  const value = url.trim()
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), SETTLE_MS)
    return () => clearTimeout(timer)
  }, [value])
  const query = useQuery({
    ...gitRepositoryQuery(settled),
    enabled: settled !== "" && !namesLogin(settled),
  })
  const current = settled === value
  const problem = urlProblem(value, {
    current,
    answered: query.data !== undefined,
    refused: query.error instanceof ApiError && query.error.status === 422,
    failed: query.isError,
  })
  return { repo: current ? query.data : undefined, problem }
}
