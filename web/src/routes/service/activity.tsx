// The recent activity of a service: its deployments and restarts, or the runs of a schedule.
import { useQuery } from "@tanstack/react-query"

import { isUnread, shownData, type Schemas } from "@/api/client"
import { releasesQuery, taskRunsQuery } from "@/api/queries/deployments"
import { Activity, useStops, type Happened } from "@/components/activity"
import { buildReadHint } from "@/components/refused"
import { More } from "@/components/bits"
import { useSentence, useT } from "@/i18n"
import { capitalized } from "@/lib/format"
import { shortSha } from "@/model/builds"
import { madeBy } from "@/model/deployments"
import { datedReleases, wentBack } from "@/model/recent"
import { imageDifference, statusOf, type Service } from "@/model/service"
import type { ServicePlace } from "@/lib/page-places"
import { useServiceBuilds } from "@/routes/service/builds"
import { useReleaseWords } from "@/routes/service/release-words"
import { useGoBack } from "@/routes/service/standing"
import { useSeconds } from "@/routes/service/task-runs"

interface Shown {
  project: string
  service: Service
  onTab: (place: ServicePlace) => void
  className?: string
}

export function ServiceActivity({ project, service, onTab, className }: Shown) {
  const t = useT()
  const releases = useQuery(releasesQuery(project, service.kind, service.name))
  const { items = [], repositories = {} } = shownData(releases) ?? {}
  const { builds } = useServiceBuilds(project, service)
  const words = useDeploymentWords(builds, repositories)
  const missing =
    builds.incomplete && service.buildSources ? buildReadHint(t, builds.errors) : undefined
  const failing = statusOf(service).health === "fail"
  const stops = useStops(project, service, service.pods, { failing })
  const back = useGoBack(project, service).plan?.changes.find((c) => c.op === "rollback")
  const deployments = datedReleases(items).map(({ release }): Happened => {
    const older = items[items.indexOf(release) + 1]
    const meta = release.current
      ? t("recent.current")
      : back?.revision === release.revision
        ? t("recent.canGoBack")
        : versions(older, release)
    return {
      id: release.name,
      at: release.createdAt ?? undefined,
      title: words(release),
      meta,
      kind: "deployed",
    }
  })
  return (
    <Activity
      className={className}
      items={[...stops, ...deployments]}
      loading={releases.isPending}
      failed={isUnread(releases) ? t("recent.deploymentsFailed") : missing}
      note={wentBack(items) ? t("recent.wentBack") : undefined}
      action={<More onClick={() => onTab("deployments")}>{t("deployments.see")}</More>}
    />
  )
}

/** "1.4.0 → 1.4.1", when only the version of its one image changed. */
function versions(older: Schemas.WorkloadRelease | undefined, release: Schemas.WorkloadRelease) {
  const [before, after] = [older?.images[0], release.images[0]]
  if (release.images.length !== 1 || !before || !after || before === after) return undefined
  const { from, to } = imageDifference(before, after)
  return from && !from.includes("/") && from !== before ? `${from} → ${to}` : undefined
}

/** What a deployment changed; one of a new build names its commit or that a folder was uploaded. */
function useDeploymentWords(
  builds: ReturnType<typeof useServiceBuilds>["builds"],
  repositories: Record<string, string>,
) {
  const t = useT()
  const write = useSentence()
  const words = useReleaseWords()
  return (release: Schemas.WorkloadRelease): string => {
    const run = release.images.flatMap(
      (image) => madeBy(image, builds.candidates, builds.runs, repositories, builds.chosen) ?? [],
    )[0]
    const changed = release.changed ?? []
    const image = changed.find(({ key }) => key === "release.changed.image")
    if (!run || !(image || changed.some(({ key }) => key === "release.changed.first")))
      return words(release) ?? t("recent.deployed")
    const what = run.build.archive
      ? t("recent.uploaded")
      : t("recent.commit", shortSha(run.run.revision))
    return t("common.changes", [
      what,
      ...changed.filter((c) => c !== image && c.key !== "release.changed.first").map(write),
    ])
  }
}

export function ScheduleActivity({ project, service, onTab, className }: Shown) {
  const t = useT()
  const query = useQuery(taskRunsQuery(project, service.name))
  const seconds = useSeconds()
  const runs = shownData(query)?.runs ?? []
  return (
    <Activity
      className={className}
      items={runs.map((run): Happened => {
        const took = seconds.of(run)
        return {
          id: run.name,
          at: run.startedAt ?? undefined,
          title: capitalized(t(`tasks.ended.${run.status}`)),
          meta: t("common.clauses", [
            ...(run.manual ? [t("tasks.manual")] : []),
            ...(took === undefined ? [] : [t("tasks.took", took)]),
          ]),
          kind: run.status === "failed" ? "fail" : "done",
        }
      })}
      loading={query.isPending}
      failed={isUnread(query) ? t("recent.runsFailed") : undefined}
      action={<More onClick={() => onTab("deployments")}>{t("tasks.see")}</More>}
    />
  )
}
