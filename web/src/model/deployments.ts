// A service's releases and the builds that made their images, as one history.
import { runFinished, runsOf, tagOf, digestOf, type Build, type BuildRun } from "@/model/builds"
import type { ReleaseRow } from "@/model/changes"

/** A run and the Build it is of. */
export interface BuildOf {
  build: Build
  run: BuildRun
}

export type HistoryRow =
  | { kind: "release"; at?: string; row: ReleaseRow; builds: BuildOf[] }
  | ({ kind: "build"; at?: string } & BuildOf)

export interface History {
  /** The running release, else the newest while the cluster names none, then the builds under way. */
  now: HistoryRow[]
  /** The other releases and builds, newest first. */
  earlier: HistoryRow[]
}

const time = (at?: string | null) => (at ? Date.parse(at) : 0)

/** Whether `run` pushed `image`: the same digest, or one of its tags when `image` has none. */
function pushed({ build, run }: BuildOf, image: string, repository: string | undefined): boolean {
  if (!build.repository || build.repository !== repository) return false
  const digest = digestOf(image)
  if (digest && run.digest) return digest === run.digest
  const tag = tagOf(image)
  return tag !== undefined && run.tags.includes(tag)
}

/** The run that made `image`. */
export const madeBy = (
  image: string,
  builds: readonly Build[],
  runs: readonly BuildRun[],
  repositories: Record<string, string>,
): BuildOf | undefined =>
  builds
    .flatMap((build) => runsOf(runs, build).map((run) => ({ build, run })))
    .find((made) => pushed(made, image, repositories[image]))

/** One history of `releases` and of the runs of `builds`. A build shows with the first release
 * that runs its image; later releases of the same image changed something else. */
export function historyOf(
  releases: readonly ReleaseRow[],
  builds: readonly Build[],
  runs: readonly BuildRun[],
  repositories: Record<string, string>,
): History {
  const all = builds.flatMap((build) => runsOf(runs, build).map((run) => ({ build, run })))
  const oldestFirst = releases.toSorted((a, b) => a.release.revision - b.release.revision)
  const releaseOf = new Map(
    all.map((made) => [
      made.run.name,
      oldestFirst.find(({ release }) =>
        release.images.some((image) => pushed(made, image, repositories[image])),
      )?.release.name,
    ]),
  )
  const rows: HistoryRow[] = [
    ...releases.map((row) => ({
      kind: "release" as const,
      at: row.entry?.at ?? row.release.createdAt ?? undefined,
      row,
      builds: all.filter(({ run }) => releaseOf.get(run.name) === row.release.name),
    })),
    ...all
      .filter(({ run }) => releaseOf.get(run.name) === undefined)
      .map((made) => ({
        kind: "build" as const,
        at: made.run.startedAt ?? made.run.createdAt ?? undefined,
        ...made,
      })),
  ]
  const running = releases.find(({ release }) => release.current) ?? oldestFirst.at(-1)
  const isNow = (row: HistoryRow) =>
    row.kind === "release" ? row.row === running : !runFinished(row.run)
  return {
    now: rows.filter(isNow),
    earlier: rows.filter((row) => !isNow(row)).toSorted((a, b) => time(b.at) - time(a.at)),
  }
}
