// A service's releases, the running one first, and what happened since it started. The
// API's timeline holds releases, writes by any tool, warnings and terminations; releases join
// it by revision for who started them. Without a timeline, warning events stand in for it.
import type { Schemas } from "@/api/client"
import { isWarning, type Event } from "@/model/service"

type Release = Schemas.WorkloadRelease
export type TimelineEntry = Schemas.TimelineEntry

/** Something that happened since the running release started. */
export type Happening =
  | { kind: "warning"; at?: string; event: Event }
  | { kind: "timeline"; at: string; entry: TimelineEntry }

export interface ReleaseRow {
  release: Release
  /** The timeline's entry for it: who started it, and when. */
  entry?: TimelineEntry
  /** Newest first. */
  happened: Happening[]
  /** A rollback made it run again at a time nothing records, so what happened since may belong
   * to the release before. */
  unsure?: boolean
}

const time = (at?: string | null) => (at ? Date.parse(at) : 0)

export const isTrouble = (happening: Happening) =>
  happening.kind === "warning" ||
  happening.entry.kind === "warning" ||
  happening.entry.kind === "termination"

/** One row per release, the running one first, then newest first. Only the running release lists
 * what happened since it started: the cluster keeps events about an hour, so an older release
 * rarely has any left. A rollback reuses an old ReplicaSet under a new revision, so its start is
 * known only to be after every lower revision's: then nothing is listed, since it may have
 * happened under the release before. */
export function historyOf(
  releases: Release[],
  events: Event[],
  timeline?: TimelineEntry[],
): ReleaseRow[] {
  const rows = releases
    .map((release): ReleaseRow => ({
      release,
      entry: timeline?.find(
        (e) => e.kind === "release" && e.release?.revision === release.revision,
      ),
      happened: [],
    }))
    .toSorted(
      (a, b) =>
        Number(b.release.current) - Number(a.release.current) ||
        b.release.revision - a.release.revision,
    )
  const running = rows[0]
  if (!running) return rows
  const own = (row: ReleaseRow) => time(row.entry?.at ?? row.release.createdAt)
  const lower = rows.filter((r) => r.release.revision < running.release.revision).map(own)
  const start = Math.max(own(running), ...lower)
  if (own(running) < start) {
    running.unsure = true
    return rows
  }
  const happenings: Happening[] = timeline
    ? timeline
        .filter((entry) => entry.kind !== "release")
        .map((entry) => ({ kind: "timeline", at: entry.at, entry }))
    : events
        .filter(isWarning)
        .map((event) => ({ kind: "warning", at: event.lastSeenAt ?? undefined, event }))
  running.happened = happenings
    .filter((happening) => time(happening.at) >= start)
    .toSorted((a, b) => time(b.at) - time(a.at))
  return rows
}
