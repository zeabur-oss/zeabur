import type { Schemas } from "@/api/client"
import { useSentence, useT } from "@/i18n"

/** The changes a title names before it counts the rest. */
const NAMED = 2

/** What a release changed, in a few words; undefined when the cluster no longer knows. */
export function useReleaseWords() {
  const t = useT()
  const write = useSentence()
  return (release: Schemas.WorkloadRelease): string | undefined => {
    const changed = release.changed ?? []
    if (changed.length === 0) return undefined
    const more = changed.length - NAMED
    return [
      ...changed.slice(0, NAMED).map(write),
      ...(more > 0 ? [t("deployments.andMore", more)] : []),
    ].join(t("common.sep"))
  }
}
