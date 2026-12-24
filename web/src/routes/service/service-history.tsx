// The recent history of a service: its deployments, its replicas' restarts and what it used.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { useLogsReadable } from "@/api/logs-access"
import { releasesQuery, usageQuery } from "@/api/queries"
import { More } from "@/components/bits"
import { FactValue, LineButton, OverviewFact } from "@/components/overview-card"
import { Explain } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { podLogsLink } from "@/lib/place"
import { isNotInstalled, unreadError } from "@/lib/status"
import { datedReleases, lastStops, wentBack } from "@/model/recent"
import { shortPodName, type Pod, type Service } from "@/model/service"
import { measured, sumUsage, templateAmounts, type Amount } from "@/model/usage"
import type { ServicePlace } from "@/routes/search"
import {
  NearLimit,
  RecentHistory,
  useResource,
  type Happened,
  type Recent,
} from "@/routes/service/recent-history"
import { useReleaseWords } from "@/routes/service/release-words"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

type OnTab = (place: ServicePlace) => void

/** The replicas' last restarts as the cluster keeps them, each with the logs from before it. */
export function useStops(
  project: string,
  owner: { kind: string; name: string },
  pods: Pod[],
  linked = true,
): Happened[] {
  const t = useT()
  const logs = useLogsReadable(project)
  return lastStops(pods).map((stop) => ({
    id: `${stop.pod}/${stop.container}`,
    at: stop.at,
    title: t("recent.restarted", shortPodName(owner, { name: stop.pod })),
    meta: [
      stop.outOfMemory ? t("usage.markerOom") : t("recent.exitCode", stop.exitCode),
      t("recent.inAll", stop.restarts),
    ].join(t("common.sep")),
    tone: stop.outOfMemory ? "fail" : "warn",
    action:
      logs && linked ? (
        <Link
          {...podLogsLink(project, owner, stop.pod, {
            previous: true,
            container: stop.container,
          })}
          className={buttonVariants({ variant: "ghost", size: "xs" })}
          aria-label={t("pod.logsOf", stop.pod)}
        >
          {t("tab.logs")}
        </Link>
      ) : undefined,
  }))
}

export function ServiceHistory({
  project,
  service,
  recent,
  onTab,
}: {
  project: string
  service: Service
  recent: Recent
  onTab: OnTab
}) {
  const t = useT()
  const words = useReleaseWords()
  const releases = useQuery(releasesQuery(project, service.kind, service.name))
  const items = releases.data?.items ?? []
  const deployments = datedReleases(items).map(({ release }): Happened => ({
    id: release.name,
    at: release.createdAt ?? undefined,
    title: words(release) ?? t("recent.deployed"),
    meta: release.current ? t("releases.current") : undefined,
    tone: release.current ? "ok" : "idle",
    onOpen: () => onTab("deployments"),
  }))
  const stored = recent.state === "installed" || recent.state === "empty"
  return (
    <RecentHistory
      recent={recent}
      lane={{
        label: t("recent.deployments"),
        items: deployments,
        empty: (range) => t("recent.noDeployments", range),
        none: releases.isPending
          ? t("common.loading")
          : releases.data && items.length === 0
            ? t("recent.noReleases")
            : undefined,
        since: releases.data?.knownSince,
        sinceNote: (date) => t("recent.deploymentsSince", date),
        failed: releases.isError ? t("recent.deploymentsFailed") : undefined,
      }}
      stops={useStops(project, service, service.pods)}
      limits={templateAmounts(service).limits}
      created={service.createdAt}
      notes={[wentBack(items) ? t("recent.wentBack") : undefined]}
      action={
        <More onClick={() => onTab(stored ? "usage" : "deployments")}>
          {t(stored ? "usage.see" : "deployments.see")}
        </More>
      }
    />
  )
}

/** Live memory and CPU, where no metrics store draws them over time. */
export function UsageFacts({
  project,
  pods,
  limits,
  onOpen,
}: {
  project: string
  pods: Pod[]
  /** What one replica is limited to. */
  limits: Amount
  /** Opens the Usage tab, where there is one. */
  onOpen?: () => void
}) {
  const t = useT()
  const usage = useQuery(usageQuery(project))
  const error = usage.data ? unreadError(usage.data.pods) : undefined
  if (usage.isError || (error && !isNotInstalled(error)))
    return (
      <OverviewFact label={t("recent.usage")}>
        <FactValue>
          <StatusDot health="warn" />
          <span className="text-secondary">{t("recent.usageFailed")}</span>
        </FactValue>
      </OverviewFact>
    )
  const sum = usage.data && sumUsage(measured({ pods }, usage.data))
  if (!sum?.pods) return null
  return (["memory", "cpu"] as const).map((kind) => (
    <UsageFact
      key={kind}
      kind={kind}
      used={sum[kind]}
      each={limits[kind]}
      counted={sum.pods}
      replicas={pods.length}
      onOpen={onOpen}
    />
  ))
}

/** What the measured replicas use together, against what they are limited to. */
function UsageFact({
  kind,
  used,
  each,
  counted,
  replicas,
  onOpen,
}: {
  kind: "memory" | "cpu"
  used?: number
  /** What one replica is limited to. */
  each?: number
  counted: number
  replicas: number
  onOpen?: () => void
}) {
  const t = useT()
  const { label, means, format } = useResource(kind)
  if (used === undefined) return null
  const limit = each === undefined ? undefined : each * counted
  const said = (
    <>
      <NearLimit kind={kind} used={used} limit={limit} />
      <span className="tabular-nums">{format(used)}</span>
      <span className="text-secondary tabular-nums">
        {limit === undefined ? t("usage.noMax") : t("usage.maxWord", format(limit))}
      </span>
      {counted < replicas ? (
        <span className="text-secondary">{t("usage.sampledOf", counted, replicas)}</span>
      ) : null}
    </>
  )
  return (
    <OverviewFact label={<Explain means={means}>{label}</Explain>}>
      {onOpen ? <LineButton onClick={onOpen}>{said}</LineButton> : <FactValue>{said}</FactValue>}
    </OverviewFact>
  )
}
