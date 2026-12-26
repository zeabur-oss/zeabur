// The first thing on a service's Overview: how it stands, why, and what to do about it.
import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { More } from "@/components/bits"
import {
  DiagnosisDrawer,
  DiagnosisLine,
  aboutReplicas,
  diagnosisAction,
  diagnosisKey,
  NextFix,
} from "@/components/diagnoses"
import { GateTip, useGate, useHereGate } from "@/components/gate"
import { LineButton, OverviewState } from "@/components/overview-card"
import { usePlanner } from "@/components/plan/planner"
import { StatusDot, useStatusWord } from "@/components/status"
import { UploadProgress } from "@/components/upload-folder"
import { nextStep, quiet, type ButtonLook } from "@/components/wrong-port"
import { useI18n, useSentence, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import { routeOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import { sinceOf } from "@/model/recent"
import { isHealthy, replicaCounts, restartsOf, statusOf, type Service } from "@/model/service"
import { saidNothing } from "@/model/failure"
import type { ServicePlace } from "@/routes/search"
import { ChooseSource } from "@/routes/service/choose-source"
import { buildChoices } from "@/model/builds"
import { UploadAction, useServiceBuilds } from "@/routes/service/builds"
import { FailureFacts, JustBefore, useFailure } from "@/routes/service/failure"
import { TaskActions, TaskWhen } from "@/routes/service/task-runs"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

type OnTab = (place: ServicePlace, pod?: string) => void
type RolloutProgress = Schemas.RolloutProgress

interface Standing {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
  onTab: OnTab
}

/** How the service stands, in the project page's word for it: since when or why, and the next step.
 * The rest of a cause opens beside the page. */
export function StatusCard({
  routes,
  problems,
  ...standing
}: Standing & {
  routes: Schemas.RouteTraceView[]
  /** What is wrong with the service, worst first; a domain's trouble is shown with the domain. */
  problems: Schemas.Diagnosis[]
}) {
  const { project, service, said, onTab } = standing
  const word = useStatusWord()
  const [opened, setOpened] = useState<Schemas.Diagnosis>()
  const status = statusOf(service)
  const { cause, failure } = useCause(project, service)
  const others = problems.filter((d) => d !== cause)
  // A newer read of the same problem has other counts and times.
  const open = opened && (service.diagnoses?.find((d) => sameProblem(d, opened)) ?? opened)
  return (
    <OverviewState
      health={status.health}
      word={word(status)}
      {...(cause
        ? {
            since: <Why cause={cause} service={service} onMore={() => setOpened(cause)} />,
            actions: (
              <FixActions cause={cause} routes={routes} undo={failure?.rollback} {...standing} />
            ),
          }
        : { since: <SinceLine {...standing} />, actions: <PlainActions {...standing} /> })}
    >
      {failure ? <JustBefore failure={failure} onOpen={() => setOpened(cause)} /> : null}
      <Uploading project={project} service={service} />
      <Others problems={others} warnings={said.warnings.length} onOpen={setOpened} onTab={onTab} />
      {open ? (
        <Opened
          d={open}
          failure={open === cause ? failure : undefined}
          routes={routes}
          holds={open === (cause ?? others[0])}
          onClose={() => setOpened(undefined)}
          {...standing}
        />
      ) : null}
    </OverviewState>
  )
}

const sameProblem = (a: Schemas.Diagnosis, b: Schemas.Diagnosis) =>
  diagnosisKey(a) === diagnosisKey(b)

/** Why the service stands as it does, and what else is known when that is not. */
function useCause(project: string, service: Service) {
  // A state that is fine is not explained by what is wrong beside it, such as an address.
  const cause = isHealthy(statusOf(service)) ? undefined : service.diagnoses?.[0]
  return { cause, failure: useFailure(project, service, cause?.causeUnknown === true) }
}

/** A diagnosis beside the page, with what is known where its cause is not. */
function Opened({
  d,
  failure,
  routes,
  holds,
  project,
  service,
  said,
  rollout,
  onClose,
}: Omit<Standing, "onTab"> & {
  d: Schemas.Diagnosis
  failure?: Schemas.ServiceFailure
  routes: Schemas.RouteTraceView[]
  /** It holds back the release that rolls out. */
  holds: boolean
  onClose: () => void
}) {
  const t = useT()
  return (
    <DiagnosisDrawer
      d={d}
      service={service}
      project={project}
      route={routeOf(d, routes)}
      known={
        failure ? <FailureFacts project={project} service={service} failure={failure} /> : undefined
      }
      fix={failure && saidNothing(failure) ? t("failure.fixNoLogs") : undefined}
      also={
        holds ? (
          <HeldRelease project={project} service={service} said={said} rollout={rollout} />
        ) : undefined
      }
      onClose={onClose}
    />
  )
}

/** The cause and how often it restarted, in one line. */
function Why({
  cause,
  service,
  onMore,
}: {
  cause: Schemas.Diagnosis
  service: Service
  onMore: () => void
}) {
  const t = useT()
  const write = useSentence()
  const restarts = restartsOf(service)
  return (
    <span className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
      <span className="min-w-0 break-words">
        {t("common.sentences", [
          cause.causeUnknown ? t("overview.causeUnknown") : write(cause.cause),
          ...(restarts > 0 ? [t("overview.restarted", restarts)] : []),
        ])}
      </span>
      <More onClick={onMore}>
        {t(cause.causeUnknown ? "overview.seeDiagnosis" : "overview.why")}
      </More>
    </span>
  )
}

/** What the state is not explained by, and the warnings nothing explains. */
function Others({
  problems,
  warnings,
  onOpen,
  onTab,
}: {
  problems: Schemas.Diagnosis[]
  /** How many warning events no diagnosis explains. */
  warnings: number
  onOpen: (d: Schemas.Diagnosis) => void
  onTab: OnTab
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  if (problems.length === 0 && warnings === 0) return null
  const shown = all ? problems : problems.slice(0, SHOWN)
  return (
    <div className="mt-3 flex flex-col items-start gap-0.5">
      {shown.map((d) => (
        <DiagnosisLine key={diagnosisKey(d)} diagnosis={d} onOpen={onOpen} />
      ))}
      {problems.length > shown.length ? (
        <More onClick={() => setAll(true)}>{t("common.more", problems.length - shown.length)}</More>
      ) : null}
      {warnings > 0 ? (
        <LineButton onClick={() => onTab("deployments")}>
          <StatusDot health="warn" />
          <span className="font-medium">{t("overview.recentWarnings", warnings)}</span>
        </LineButton>
      ) : null}
    </div>
  )
}

const SHOWN = 3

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
    <Tooltip content={formatTime(since.at, locale)}>
      <time dateTime={since.at}>{t(sinceWords[since.as], formatAgo(since.at, locale))}</time>
    </Tooltip>
  )
}

/** What a state without a cause says of itself. */
function SinceLine({ service, said, rollout }: Standing): ReactNode {
  const t = useT()
  const { word } = statusOf(service)
  const { tool } = service.provenance
  if (word === "waitingUpload") return t("builds.waitingUpload", service.name)
  if (word === "building") return t("overview.building")
  if (said.rollout.as === "card" && rollout) return <Progress service={service} rollout={rollout} />
  if (service.schedule?.suspended) return t("tasks.willNotRun")
  return (
    <span className="flex flex-wrap items-center gap-x-3">
      {service.schedule ? <TaskWhen schedule={service.schedule} /> : <Since of={service} />}
      {tool ? (
        <Tooltip content={t("common.managedByDetail", tool)}>
          <span className="cursor-help">{t("overview.managed", tool)}</span>
        </Tooltip>
      ) : null}
    </span>
  )
}

const aside = { variant: "secondary" } as const satisfies ButtonLook

/** What the server worked out, which comes before going back. */
const hasPlannedFix = (cause: Schemas.Diagnosis, route?: Schemas.RouteTraceView) =>
  cause.portFix != null || route?.fix != null

/** What goes back from the release that the cause holds. */
const heldRollback = (said: Overview, rollout?: RolloutProgress) =>
  said.rollout.as === "line" ? rollout?.rollback : undefined

/** Logs, and the one step that removes the cause. */
function FixActions({
  cause,
  project,
  service,
  said,
  rollout,
  routes,
  undo,
  onTab,
}: Standing & {
  cause: Schemas.Diagnosis
  routes: Schemas.RouteTraceView[]
  /** What undoes the change that came just before. */
  undo?: Schemas.PlanRequest | null
}) {
  const route = routeOf(cause, routes)
  const planned = hasPlannedFix(cause, route)
  const goBack = planned ? undefined : (undo ?? heldRollback(said, rollout))
  // Where the cause is in the logs and there is nothing to change, they are the next step.
  const readFirst = cause.remedy === "readLogs" && !planned && !goBack
  return (
    <>
      {/* A failing schedule may have to stop, or run again after a fix. */}
      {service.schedule ? (
        <TaskActions project={project} service={service} />
      ) : (
        <LogsButton
          project={project}
          cause={cause}
          onTab={onTab}
          look={readFirst ? nextStep : aside}
        />
      )}
      {goBack ? (
        <RollBack project={project} service={service} plan={goBack} look={nextStep} />
      ) : (
        <NextFix d={cause} project={project} service={service} route={route} />
      )}
    </>
  )
}

export function LogsButton({
  project,
  cause,
  onTab,
  look = aside,
}: {
  project: string
  cause?: Schemas.Diagnosis
  onTab: OnTab
  look?: ButtonLook
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  // The replicas' logs know nothing of the way to them or of a build.
  if (!logs || (cause && !aboutReplicas(cause))) return null
  const { tab, pod } = cause ? diagnosisAction(cause) : { tab: "logs", pod: undefined }
  return (
    <Button {...look} onClick={() => onTab("logs", tab === "logs" ? pod : cause?.pods[0])}>
      {t("deployments.seeLogs")}
    </Button>
  )
}

/** What people come for when nothing is wrong. */
function PlainActions(standing: Standing) {
  const { project, service, said, rollout, onTab } = standing
  const t = useT()
  if (service.schedule) return <TaskActions project={project} service={service} />
  if (statusOf(service).word === "scaledToZero")
    return (
      <Button variant="secondary" onClick={() => onTab("compute")}>
        {t("overview.replicaSettings")}
      </Button>
    )
  if (building(service)) return <BuildActions project={project} service={service} onTab={onTab} />
  if (said.rollout.as === "card" && rollout)
    return (
      <>
        <LogsButton project={project} onTab={onTab} />
        <RollBack project={project} service={service} plan={rollout.rollback} look={aside} />
      </>
    )
  return (
    <>
      <LogsButton project={project} onTab={onTab} />
      <NewVersion project={project} service={service} onTab={onTab} />
    </>
  )
}

/** Builds a service again from its source, or opens its image where none is built. */
export function NewVersion({
  project,
  service,
  onTab,
}: Pick<Standing, "project" | "service" | "onTab">) {
  const t = useT()
  const gate = useHereGate("build")
  const { plan, dialog } = usePlanner(project, undefined, true)
  const first = service.containers.find((c) => service.buildSources?.[c.name])
  const made = first && service.buildSources?.[first.name]?.build
  if (service.kind === "Job" || (service.provenance.tool && !made)) return null
  const unresolved = buildChoices(service).find((c) => c.container === first?.name && !c.build)
  if (unresolved)
    return <ChooseSource project={project} service={service} choice={unresolved} rebuild />
  if (!made)
    return (
      <Button variant="secondary" onClick={() => onTab("images")}>
        {t("overview.updateImage")}
      </Button>
    )
  const build = made
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="secondary"
          onClick={() =>
            void plan({ title: t("title.rebuild", build), changes: [{ op: "rebuild", build }] })
          }
        >
          {t("builds.rebuild")}
        </Button>
      </GateTip>
      {dialog}
    </>
  )
}

const building = (service: Service) =>
  ["building", "waitingUpload"].includes(statusOf(service).word)

/** The build a service waits for before its first image. */
function BuildActions({
  project,
  service,
  onTab,
}: Pick<Standing, "project" | "service" | "onTab">) {
  const t = useT()
  const build = useServiceBuilds(project, service).built[0]?.build
  const waits = statusOf(service).word === "waitingUpload" && build?.archive
  return (
    <>
      <Button variant="secondary" onClick={() => onTab("deployments")}>
        {t("overview.seeBuild")}
      </Button>
      {waits ? <UploadAction project={project} build={build.name} primary /> : null}
    </>
  )
}

/** How far a build's upload has come. */
function Uploading({ project, service }: Pick<Standing, "project" | "service">) {
  const upload = useServiceBuilds(project, service).built.find(({ build }) => build.archive)
  if (!building(service) || !upload) return null
  return <UploadProgress project={project} build={upload.build.name} />
}

/**
 * How far the newest release has come, from its own replicas. Without the releases (ReplicaSets
 * the person may not read) its replicas can't be told from older ones, so the service's are said.
 */
function useProgressWords() {
  const t = useT()
  return (service: Service, { revision, updatedReady, desired }: RolloutProgress) => {
    const counts = replicaCounts(service)
    return revision != null
      ? t("rollout.ready", updatedReady, desired)
      : t("overview.someReady", counts.ready, desired)
  }
}

function Progress({ service, rollout }: { service: Service; rollout: RolloutProgress }) {
  const t = useT()
  const write = useSentence()
  const text = useProgressWords()(service, rollout)
  return (
    <span className="flex flex-wrap items-center gap-x-3">
      {rollout.status === "progressing" ? null : <span>{write(rollout.message)}</span>}
      <span className="tabular-nums">
        <SwapText variant="number">{text}</SwapText>
      </span>
      {rollout.old > 0 ? <span>{t("rollout.older", rollout.old)}</span> : null}
    </span>
  )
}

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
      <RollBack project={project} service={service} plan={rollout.rollback} />
    </div>
  )
}

function RollBack({
  project,
  service,
  plan,
  look = quiet,
}: {
  project: string
  service: Service
  /** The changes that go back; nothing shows without them. */
  plan?: Schemas.PlanRequest | null
  look?: ButtonLook
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  if (!plan) return null
  return (
    <>
      <GateTip gate={gate}>
        <Button
          {...look}
          onClick={() =>
            void planner.plan({
              title: t("rollout.rollBack", service.name),
              changes: plan.changes,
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
