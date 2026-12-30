// A service's releases, the running one first. The API's timeline says who started each of them.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

type Release = Schemas.WorkloadRelease
type TimelineEntry = Schemas.TimelineEntry

export interface ReleaseRow {
  release: Release
  /** The timeline's entry for it: who started it, and when. */
  entry?: TimelineEntry
}

/** One row per release, the running one first, then newest first. */
export function releasesOf(releases: Release[], timeline?: TimelineEntry[]): ReleaseRow[] {
  return releases
    .map((release) => ({
      release,
      entry: timeline?.find(
        (e) => e.kind === "release" && e.release?.revision === release.revision,
      ),
    }))
    .toSorted(
      (a, b) =>
        Number(b.release.current) - Number(a.release.current) ||
        b.release.revision - a.release.revision,
    )
}

/** Who wrote it: the tool by name, or the field manager when no tool is known. */
export const writerOf = (t: Translate, writer: TimelineEntry["writer"]) =>
  writer
    ? writer.tool === "other" || writer.tool === "controller"
      ? writer.manager
      : t(`timeline.tool.${writer.tool}`)
    : undefined
