// The one place on a service's Overview that says something is wrong: each problem once, with what
// to do about it.
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { More } from "@/components/bits"
import { DiagnosisEntry, diagnosisKey } from "@/components/diagnoses"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { RouteChecks } from "@/components/route-trace"
import { Entry, FoldedRows, Section } from "@/components/section"
import { useStatusWord } from "@/components/status"
import { UploadProgress } from "@/components/upload-folder"
import { useSentence, useT } from "@/i18n"
import { routeOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import { replicaCounts, statusOf, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { UploadAction, useServiceBuilds } from "@/routes/service/builds"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Meter } from "@zeabur-oss/design-system/components/meter"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"

type OnTab = (place: ServicePlace) => void
type RolloutProgress = Schemas.RolloutProgress

const SHOWN = 5

export function Attention({
  project,
  service,
  said,
  rollout,
  routes,
  problems,
  unreached,
  onTab,
}: {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
  routes: Schemas.RouteTraceView[]
  /** What the server found, worst first: about the service, then about its addresses. */
  problems: Schemas.Diagnosis[]
  /** The addresses only this browser cannot reach. */
  unreached: Schemas.RouteTraceView[]
  onTab: OnTab
}) {
  const t = useT()
  const items: { key: string; entry: ReactNode }[] = [
    ...problems.map((d, i) => ({
      key: diagnosisKey(d),
      entry: (
        <DiagnosisEntry
          d={d}
          service={service}
          project={project}
          route={routeOf(d, routes)}
          also={
            i === 0 ? (
              <HeldRelease project={project} service={service} said={said} rollout={rollout} />
            ) : undefined
          }
        />
      ),
    })),
    ...unreached.map((route) => ({
      key: route.address,
      entry: <UnreachedEntry route={route} onTab={onTab} />,
    })),
  ]
  if (items.length === 0) return null
  return (
    <Section id="attention" title={t("attention.title")} count={items.length}>
      <FoldedRows items={items} limit={SHOWN} keyOf={(item) => item.key}>
        {(item) => item.entry}
      </FoldedRows>
    </Section>
  )
}

/** A build or a release on its way, which needs nobody. */
export function Underway({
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
  if (building(service)) return <BuildEntry project={project} service={service} onTab={onTab} />
  if (said.rollout.as !== "card" || !rollout) return null
  return <RolloutEntry project={project} service={service} data={rollout} />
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
function RolloutEntry({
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
  const title =
    known || data.status === "stuck" ? write(data.message) : t("rollout.rollingOut", service.name)
  return (
    <section aria-label={t("rollout.title")} aria-live="polite">
      <Entry health={rolloutHealth[data.status]} title={<SwapText>{title}</SwapText>}>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-secondary">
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
      </Entry>
    </section>
  )
}

const rolloutHealth = {
  progressing: "progress",
  waitsForDeletion: "progress",
  paused: "warn",
  stuck: "fail",
  done: "ok",
} as const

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
function BuildEntry({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: OnTab
}) {
  const t = useT()
  const word = useStatusWord()
  const status = statusOf(service)
  const { built } = useServiceBuilds(project, service)
  const build = built[0]?.build
  const waiting = status.word === "waitingUpload"
  const upload = build?.archive ? build.name : undefined
  return (
    <Entry health="progress" title={word(status)}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <p className="min-w-0 flex-1 basis-60 wrap-anywhere text-secondary">
          {waiting ? t("builds.waitingUpload", service.name) : t("overview.building")}
        </p>
        {waiting && upload ? <UploadAction project={project} build={upload} primary /> : null}
        <More onClick={() => onTab("deployments")}>{t("overview.seeBuild")}</More>
      </div>
      {upload ? <UploadProgress project={project} build={upload} /> : null}
    </Entry>
  )
}

/** An address the server found nothing wrong with and this browser cannot open. */
function UnreachedEntry({ route, onTab }: { route: Schemas.RouteTraceView; onTab: OnTab }) {
  const t = useT()
  return (
    <Entry health="warn" title={t("verdict.trouble.unreachable", route.address)}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <p className="min-w-0 flex-1 basis-60 text-secondary">
          {t("common.sentences", [t("browserCheck.unreachableHint"), t("browserCheck.scope")])}
        </p>
        <Button variant="outline" size="sm" onClick={() => onTab("networking")}>
          {t("verdict.reach.seeDetails")}
          <span className="sr-only"> {route.address}</span>
        </Button>
      </div>
      <RouteChecks route={route} />
    </Entry>
  )
}
