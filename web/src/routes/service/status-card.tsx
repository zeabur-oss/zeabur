// The first thing on a service's Overview: how it stands, why, and what to do about it.
import type { ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import FileTextIcon from "~icons/ph/file-text"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { More } from "@/components/bits"
import { DiagnosisBody, DiagnosisEntry, diagnosisKey } from "@/components/diagnoses"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { routeUrl } from "@/components/route-trace"
import { FoldedRows } from "@/components/section"
import { useStatusWord } from "@/components/status"
import { UploadProgress } from "@/components/upload-folder"
import { useI18n, useSentence, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import { addressesOf, routeOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import { sinceOf } from "@/model/recent"
import { isHealthy, replicaCounts, statusOf, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { UploadAction, useServiceBuilds } from "@/routes/service/builds"
import { TaskActions, TaskWhen } from "@/routes/service/task-runs"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Meter } from "@zeabur-oss/design-system/components/meter"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type OnTab = (place: ServicePlace) => void
type RolloutProgress = Schemas.RolloutProgress

/** How the service stands, in the project page's word for it: since when, why, and the one next
 * step. What else is wrong with the service follows, each once. */
export function StatusCard({
  project,
  service,
  said,
  rollout,
  routes,
  problems,
  onTab,
}: {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
  routes: Schemas.RouteTraceView[]
  /** What is wrong with the service, worst first; a domain's trouble is shown with the domain. */
  problems: Schemas.Diagnosis[]
  onTab: OnTab
}) {
  const t = useT()
  const word = useStatusWord()
  const write = useSentence()
  const status = statusOf(service)
  // A state that is fine is not explained by what is wrong beside it, such as an address.
  const cause = isHealthy(status) ? undefined : service.diagnoses?.[0]
  const others = problems.filter((d) => d !== cause)
  const held = <HeldRelease project={project} service={service} said={said} rollout={rollout} />
  return (
    <>
      <section
        aria-label={t("overview.status")}
        aria-live="polite"
        className="flex flex-col gap-4 px-5 py-5"
      >
        <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
          <div className="flex min-w-0 flex-1 basis-60 flex-col gap-1">
            <h2 className="type-name font-medium text-main">
              <SwapText>{word(status)}</SwapText>
            </h2>
            {service.schedule ? (
              <p className="type-body text-secondary">
                <TaskWhen schedule={service.schedule} />
              </p>
            ) : (
              <Since of={service} />
            )}
          </div>
          {cause ? null : (
            <NextStep
              project={project}
              service={service}
              routes={routes}
              said={said}
              onTab={onTab}
            />
          )}
        </div>
        {cause ? (
          <div className="flex flex-col gap-1.5 type-body">
            <p className="text-sm font-medium break-words text-main">{write(cause.cause)}</p>
            <DiagnosisBody
              d={cause}
              service={service}
              project={project}
              route={routeOf(cause, routes)}
              lead
              also={held}
            />
          </div>
        ) : null}
        <Underway project={project} service={service} said={said} rollout={rollout} onTab={onTab} />
      </section>
      <FoldedRows items={others} limit={SHOWN} keyOf={diagnosisKey}>
        {(d) => (
          <DiagnosisEntry
            d={d}
            service={service}
            project={project}
            route={routeOf(d, routes)}
            also={!cause && d === others[0] ? held : undefined}
          />
        )}
      </FoldedRows>
    </>
  )
}

const SHOWN = 5

const sinceWords = {
  stopped: "overview.lastStopped",
  waiting: "overview.waitingSince",
  started: "overview.started",
} as const

export function Since({ of }: { of: Parameters<typeof sinceOf>[0] }) {
  const t = useT()
  const { locale } = useI18n()
  const since = sinceOf(of)
  if (!since) return null
  return (
    <p className="type-body text-secondary">
      <Tooltip content={formatTime(since.at, locale)}>
        <time dateTime={since.at}>{t(sinceWords[since.as], formatAgo(since.at, locale))}</time>
      </Tooltip>
    </p>
  )
}

const opens = (site: Schemas.RouteTraceView) =>
  !site.address.includes("*") && site.status !== "failed" && site.domain?.setup !== "invalid"

/** What people come for when nothing is wrong. */
function NextStep({
  project,
  service,
  routes,
  said,
  onTab,
}: {
  project: string
  service: Service
  routes: Schemas.RouteTraceView[]
  said: Overview
  onTab: OnTab
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  if (service.schedule)
    return (
      <div className="flex shrink-0 items-center gap-2">
        <TaskActions project={project} service={service} />
      </div>
    )
  if (statusOf(service).word === "scaledToZero")
    return (
      <Button variant="outline" size="sm" onClick={() => onTab("compute")}>
        {t("overview.replicaSettings")}
      </Button>
    )
  if (building(service) || said.rollout.as === "card") return null
  const [site] = addressesOf(routes).domains
  if (site && opens(site) && !said.waiting.has(site.address))
    return (
      <a
        href={routeUrl(site)}
        target="_blank"
        rel="noreferrer noopener"
        className={buttonVariants({ size: "sm" })}
      >
        <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-start" />
        {t("overview.openSite")}
        <span className="sr-only"> {t("common.newTab")}</span>
      </a>
    )
  if (!logs) return null
  return (
    <Button variant="outline" size="sm" onClick={() => onTab("logs")}>
      <FileTextIcon aria-hidden="true" data-icon="inline-start" />
      {t("diagnosis.action.logs")}
    </Button>
  )
}

/** A build or a release on its way, which needs nobody. */
function Underway({
  project,
  service,
  said,
  rollout,
  onTab,
}: {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
  onTab: OnTab
}): ReactNode {
  if (building(service)) return <BuildProgress project={project} service={service} onTab={onTab} />
  if (said.rollout.as !== "card" || !rollout) return null
  return <Rollout project={project} service={service} data={rollout} />
}

const building = (service: Service) =>
  ["building", "waitingUpload"].includes(statusOf(service).word)

const heldLabels = {
  waits: "rollout.waitsLine",
  stuck: "rollout.stuckLine",
  notReady: "status.notReady",
} as const

/** The release that the first problem holds back. */
function HeldRelease({
  project,
  service,
  said,
  rollout,
}: {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
}) {
  const t = useT()
  if (said.rollout.as !== "line" || !rollout) return null
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
      <p className="min-w-0 flex-1 basis-60">
        <span className="font-medium">
          {t(heldLabels[said.rollout.label])}
          {t("common.colon")}
        </span>
        <span className="tabular-nums">
          {t("rollout.ready", rollout.updatedReady, rollout.desired)}
        </span>
      </p>
      <RollBack project={project} service={service} rollout={rollout} />
    </div>
  )
}

/**
 * How far the newest release has come, from its own replicas. Without the releases (ReplicaSets
 * the person may not read) its replicas can't be told from older ones, so the service's are said.
 */
function Rollout({
  project,
  service,
  data,
}: {
  project: string
  service: Service
  data: RolloutProgress
}) {
  const t = useT()
  const write = useSentence()
  const known = data.revision != null
  const counts = replicaCounts(service)
  const ready = known ? data.updatedReady : counts.ready
  const progress = known
    ? t("rollout.ready", data.updatedReady, data.desired)
    : t("overview.someReady", counts.ready, data.desired)
  return (
    <div className="flex flex-col gap-2 type-body text-secondary">
      {data.status === "progressing" ? null : (
        <p className="text-sm font-medium text-main">{write(data.message)}</p>
      )}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {data.revision ? <span>{t("changes.release", data.revision)}</span> : null}
        <span className="tabular-nums">
          <SwapText variant="number">{progress}</SwapText>
        </span>
        {data.old > 0 ? <span>{t("rollout.older", data.old)}</span> : null}
        <span className="ml-auto">
          <RollBack project={project} service={service} rollout={data} />
        </span>
      </div>
      <Meter value={Math.min(ready, data.desired) / data.desired} label={progress} />
    </div>
  )
}

function RollBack({
  project,
  service,
  rollout,
}: {
  project: string
  service: Service
  rollout: RolloutProgress
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  const { rollback } = rollout
  if (!rollback) return null
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            void planner.plan({
              title: t("rollout.rollBack", service.name),
              changes: rollback.changes,
              service: { kind: service.kind, name: service.name },
            })
          }
        >
          {t("rollout.rollBackButton")}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}

/** The build a service waits for before its first image. */
function BuildProgress({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: OnTab
}) {
  const t = useT()
  const { built } = useServiceBuilds(project, service)
  const build = built[0]?.build
  const waiting = statusOf(service).word === "waitingUpload"
  const upload = build?.archive ? build.name : undefined
  return (
    <div className="flex flex-col gap-2 type-body">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <p className="min-w-0 flex-1 basis-60 wrap-anywhere text-secondary">
          {waiting ? t("builds.waitingUpload", service.name) : t("overview.building")}
        </p>
        {waiting && upload ? <UploadAction project={project} build={upload} primary /> : null}
        <More onClick={() => onTab("deployments")}>{t("overview.seeBuild")}</More>
      </div>
      {upload ? <UploadProgress project={project} build={upload} /> : null}
    </div>
  )
}
