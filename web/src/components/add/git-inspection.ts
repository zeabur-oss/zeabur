import { useQuery } from "@tanstack/react-query"

import { sourceInspectionQuery } from "@/api/queries/create"
import type { FoundFiles } from "@/components/add/built-service"
import type { GitSourceState } from "@/components/add/git-source-fields"
import { useSettled } from "@/components/add/image-port"
import { tcpPorts } from "@/model/image-ports"
import { pathProblem, sourceFolder } from "@/model/git-service"

/** What Zeabur finds in the repository once its address, branch and folder stop changing.
 * `unread`: it looked, or cannot look, and does not know. */
export function useGitInspection(git: GitSourceState): {
  reading: boolean
  unread: boolean
  found: FoundFiles
} {
  const { form, problems, resolved } = git
  const askable = !problems.url && !problems.branch && !pathProblem(form.directory)
  const request = {
    url: resolved.url.trim(),
    ...sourceFolder(form),
  }
  const key = JSON.stringify(request)
  const settled = useSettled(key)
  const query = useQuery({
    ...sourceInspectionQuery(git.project, JSON.parse(settled) as typeof request),
    enabled: askable && settled === key,
  })
  if (!askable) return { reading: false, unread: false, found: { dockerfile: false } }
  const reading = settled !== key || query.isPending
  if (reading) return { reading, unread: false, found: { dockerfile: false } }
  const { dockerfile } = query.data ?? {}
  return {
    reading,
    unread: dockerfile == null,
    found: { dockerfile: dockerfile ?? undefined, ports: tcpPorts(query.data) },
  }
}
