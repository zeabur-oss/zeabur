// The first thing on a service's Overview while there is something to say: why it stands as the bar
// says, and what to do about it.
import { useState, type ReactNode } from "react"
import HammerIcon from "~icons/ph/hammer"
import PackageIcon from "~icons/ph/package"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { ActButton, type Act } from "@/components/act"
import { More } from "@/components/bits"
import {
  DiagnosisDrawer,
  DiagnosisLine,
  aboutReplicas,
  diagnosisAction,
  diagnosisKey,
  NextFix,
} from "@/components/diagnoses"
import { useGate, useHereGate } from "@/components/gate"
import { LineButton, OverviewState } from "@/components/overview-card"
import { usePlanner } from "@/components/plan/planner"
import { StatusDot } from "@/components/status"
import { UploadProgress } from "@/components/upload-folder"
import { nextStep, quiet, type ButtonLook } from "@/components/wrong-port"
import { useI18n, useSentence, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import { routeOf } from "@/model/address-reach"
import type { Overview } from "@/model/overview"
import { sinceOf } from "@/model/recent"
import { replicaCounts, restartsOf, statusOf, type Service } from "@/model/service"
import { saidNothing } from "@/model/failure"
import type { ServicePlace } from "@/routes/search"
import { UploadAction, useServiceBuilds } from "@/routes/service/builds"
import { FailureFacts, JustBefore } from "@/routes/service/failure"
import { useCause, useGoBack } from "@/routes/service/standing"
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

/** Why the service stands as the bar says, and the next step; nothing when neither has more to
 * say. The rest of a cause opens beside the page. */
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
  const [opened, setOpened] = useState<Schemas.Diagnosis>()
  const { cause, failure } = useCause(project, service)
  const plain = usePlain(standing)
  const others = problems.filter((d) => d !== cause)
  // A newer read of the same problem has other counts and times.
  const open = opened && (service.diagnoses?.find((d) => sameProblem(d, opened)) ?? opened)
  const warnings = said.warnings.length
  if (!cause && !plain && others.length === 0 && warnings === 0) return null
  return (
    <OverviewState
      {...(cause
        ? {
            since: <Why cause={cause} service={service} onMore={() => setOpened(cause)} />,
            actions: (
              <FixActions cause={cause} routes={routes} undo={failure?.rollback} {...standing} />
            ),
          }
        : plain)}
    >
      {failure ? <JustBefore failure={failure} onOpen={() => setOpened(cause)} /> : null}
      <Uploading project={project} service={service} />
      <Others problems={others} warnings={warnings} onOpen={setOpened} onTab={onTab} />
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

/** The cause, and how often it restarted where the bar has no room for it. */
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
        {cause.causeUnknown ? t("overview.causeUnknown") : write(cause.cause)}
        {restarts > 0 ? (
          <span className="@3xl:hidden">
            {t("common.gap")}
            {t("overview.restarted", restarts)}
          </span>
        ) : null}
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
    <div className="mt-3 first:mt-0 flex flex-col items-start gap-0.5">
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

/** What a state without a cause has to say or offer, beside the bar. */
function usePlain(standing: Standing): { since?: ReactNode; actions?: ReactNode } | undefined {
  const { project, service, said, rollout, onTab } = standing
  const t = useT()
  const back = useGoBack(project, service)
  const { word } = statusOf(service)
  const { tool } = service.provenance
  if (building(service))
    return {
      since: word === "building" ? t("overview.building") : t("builds.waitingUpload", service.name),
      actions: <BuildActions project={project} service={service} onTab={onTab} />,
    }
  if (word === "scaledToZero")
    return {
      actions: (
        <Button variant="secondary" onClick={() => onTab("compute")}>
          {t("overview.replicaSettings")}
        </Button>
      ),
    }
  if (said.rollout.as === "card" && rollout)
    return {
      since: <Progress service={service} rollout={rollout} />,
      actions: back.plan ? null : (
        <RollBack project={project} service={service} plan={rollout.rollback} look={aside} />
      ),
    }
  if (!tool) return undefined
  return {
    since: (
      <Tooltip content={t("common.managedByDetail", tool)}>
        <span className="cursor-help">{t("overview.managed", tool)}</span>
      </Tooltip>
    ),
  }
}

const aside = { variant: "secondary" } as const satisfies ButtonLook

/** What the server worked out, which comes before going back. */
const hasPlannedFix = (cause: Schemas.Diagnosis, route?: Schemas.RouteTraceView) =>
  cause.portFix != null || route?.fix != null

/** What goes back from the release that the cause holds. */
const heldRollback = (said: Overview, rollout?: RolloutProgress) =>
  said.rollout.as === "line" ? rollout?.rollback : undefined

/** The one step that removes the cause; going back is in the bar where that has it. */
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
  const inBar = useGoBack(project, service).plan !== undefined
  const route = routeOf(cause, routes)
  const planned = hasPlannedFix(cause, route)
  const goBack = planned ? undefined : (undo ?? heldRollback(said, rollout))
  // Where the cause is in the logs and there is nothing to change, they are the next step.
  if (cause.remedy === "readLogs" && !planned && !goBack && !service.schedule)
    return <LogsButton project={project} cause={cause} onTab={onTab} look={nextStep} />
  if (!goBack) return <NextFix d={cause} project={project} service={service} route={route} />
  if (inBar) return null
  return <RollBack project={project} service={service} plan={goBack} look={nextStep} />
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

/** Building a service again from its source, or opening its image where none is built. */
export function useNewVersion({
  project,
  service,
  onTab,
}: Pick<Standing, "project" | "service" | "onTab">) {
  const t = useT()
  const gate = useHereGate("build")
  const { plan, dialog } = usePlanner(project, undefined, true)
  const [made] = useServiceBuilds(project, service).built
  if (service.kind === "Job" || (service.provenance.tool && !made))
    return { act: undefined, dialog: null }
  const act: Act = made
    ? {
        label: t("builds.rebuild"),
        icon: HammerIcon,
        gate,
        run: () =>
          void plan({
            title: t("title.rebuild", made.build.name),
            changes: [{ op: "rebuild", build: made.build.name }],
          }),
      }
    : {
        label: t("overview.updateImage"),
        icon: PackageIcon,
        gate: { open: true },
        run: () => onTab("images"),
      }
  return { act, dialog }
}

export function NewVersion(props: Pick<Standing, "project" | "service" | "onTab">) {
  const { act, dialog } = useNewVersion(props)
  if (!act) return null
  return (
    <>
      <ActButton act={{ ...act, icon: undefined }} variant="secondary" />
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

/** Going back with `plan`; nothing without one. */
export function useRollBack(project: string, service: Service, plan?: Schemas.PlanRequest | null) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  const act: Act | undefined = plan
    ? {
        label: t("rollout.rollBackButton"),
        gate,
        run: () =>
          void planner.plan({
            title: t("rollout.rollBack", service.name),
            changes: plan.changes,
            service: { kind: service.kind, name: service.name },
          }),
      }
    : undefined
  return { act, dialog: planner.dialog }
}

function RollBack({
  project,
  service,
  plan,
  look = quiet,
}: {
  project: string
  service: Service
  plan?: Schemas.PlanRequest | null
  look?: ButtonLook
}) {
  const { act, dialog } = useRollBack(project, service, plan)
  if (!act) return null
  return (
    <>
      <ActButton act={act} {...look} />
      {dialog}
    </>
  )
}
