// A service's releases, the running one first, and what the cluster still holds about the service.
// The API's timeline holds releases, writes by any tool, warnings and terminations; releases join
// it by revision for who started them. Without a timeline, warning events stand in for it.
import type { Schemas } from "@/api/client"
import { isWarning, type Event } from "@/model/service"

type Release = Schemas.WorkloadRelease
export type TimelineEntry = Schemas.TimelineEntry

/** Something the cluster still holds about the service. */
export type Happening =
  | { kind: "warning"; at?: string; event: Event }
  | { kind: "timeline"; at: string; entry: TimelineEntry }

export interface ReleaseRow {
  release: Release
  /** The timeline's entry for it: who started it, and when. */
  entry?: TimelineEntry
}

const time = (at?: string | null) => (at ? Date.parse(at) : 0)

export const isTrouble = (happening: Happening) =>
  happening.kind === "warning" ||
  happening.entry.kind === "warning" ||
  happening.entry.kind === "termination"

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

/** What the cluster still holds about the service apart from its releases, newest first. A
 * rollback reuses an old ReplicaSet or ControllerRevision and nothing records when it ran again, so
 * none of it is tied to a release. */
export function activityOf(events: Event[], timeline?: TimelineEntry[]): Happening[] {
  const happenings: Happening[] = timeline
    ? timeline
        .filter((entry) => entry.kind !== "release")
        .map((entry) => ({ kind: "timeline", at: entry.at, entry }))
    : events
        .filter(isWarning)
        .map((event) => ({ kind: "warning", at: event.lastSeenAt ?? undefined, event }))
  return happenings.toSorted((a, b) => time(b.at) - time(a.at))
}
