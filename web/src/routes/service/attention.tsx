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
import { useWrongPort } from "@/components/wrong-port"
import { useSentence, useT, type Translate } from "@/i18n"
import type { AddressTrouble } from "@/model/address-reach"
import { failureText, runsOf, type Build, type BuildRun } from "@/model/builds"
import type { Overview } from "@/model/overview"
import { replicaCounts, statusOf, type Service } from "@/model/service"
import { sameDiagnosis } from "@/model/wrong-port"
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
  addresses,
  diagnoses,
  onTab,
}: {
  project: string
  service: Service
  said: Overview
  rollout?: RolloutProgress
  addresses: AddressTrouble[]
  /** What the trace says of the addresses that fail. */
  diagnoses: Schemas.Diagnosis[]
  onTab: OnTab
}) {
  const t = useT()
  const wrong = useWrongPort(project, service)
  const stuck = rollout && stuckRelease(service, said, rollout) ? rollout : undefined
  const items: { key: string; entry: ReactNode }[] = [
    ...said.causes.map((d, i) => ({
      key: diagnosisKey(d),
      entry: (
        <DiagnosisEntry
          d={d}
          service={service}
          project={project}
          also={
            i === 0 ? (
              <HeldRelease project={project} service={service} said={said} rollout={rollout} />
            ) : undefined
          }
          wrongPort={wrong && sameDiagnosis(d, wrong.diagnosis) ? wrong : undefined}
        />
      ),
    })),
    ...(buildFailed(service)
      ? [{ key: "build", entry: <BuildEntry project={project} service={service} onTab={onTab} /> }]
      : []),
    ...(stuck
      ? [
          {
            key: "rollout",
            entry: <RolloutEntry project={project} service={service} data={stuck} />,
          },
        ]
      : []),
    ...(unexplained(service, said)
      ? [{ key: "replicas", entry: <Short service={service} /> }]
      : []),
    ...addresses.map((trouble) => ({
      key: trouble.route.address,
      entry: (
        <AddressEntry
          project={project}
          service={service}
          trouble={trouble}
          fix={diagnoses.find((d) => d.cause.params?.address === trouble.route.address)?.fix}
          onTab={onTab}
        />
      ),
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
  if (said.rollout.as !== "card" || !rollout || buildFailed(service)) return null
  if (stuckRelease(service, said, rollout)) return null
  return <RolloutEntry project={project} service={service} data={rollout} />
}

const building = (service: Service) =>
  ["building", "waitingUpload"].includes(statusOf(service).word)

const buildFailed = (service: Service) => statusOf(service).reason === "BuildFailed"

const stuckRelease = (service: Service, said: Overview, rollout: RolloutProgress) =>
  said.rollout.as === "card" &&
  rollout.status === "stuck" &&
  !building(service) &&
  !buildFailed(service)

/** Unhealthy, and nothing else on the page says why. */
function unexplained(service: Service, said: Overview): boolean {
  const { health } = statusOf(service)
  if (health !== "fail" && health !== "warn") return false
  if (building(service) || buildFailed(service)) return false
  return said.causes.length === 0 && said.rollout.as !== "card"
}

function Short({ service }: { service: Service }) {
  const t = useT()
  const word = useStatusWord()
  const { ready, desired } = replicaCounts(service)
  const status = statusOf(service)
  const crashing = service.pods.filter((pod) => pod.health === "fail").length
  const lines = [
    desired > 0 && ready === 0 ? t("overview.noneReady") : undefined,
    ready > 0 && ready < desired ? t("overview.someReady", ready, desired) : undefined,
    crashing > 0 ? t("overview.crashing", crashing) : undefined,
  ].filter((line) => line !== undefined)
  return (
    <Entry health={status.health} title={word(status)}>
      {lines.map((line) => (
        <p key={line} className="text-secondary">
          {line}
        </p>
      ))}
    </Entry>
  )
}

const heldLabels = {
  waits: "rollout.waitsLine",
  stuck: "rollout.stuckLine",
  notReady: "status.notReady",
} as const

/** The release that the first cause holds back. */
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

/** The build of a service waiting for its first image, under way or failed, or of one whose
 * latest build failed: why. */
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
  const { build, run } = latestBuild(useServiceBuilds(project, service))
  const waiting = !buildFailed(service) && status.word === "waitingUpload"
  const why = buildWhy(t, { service, build, run, waiting })
  const upload = build?.archive ? build.name : undefined
  return (
    <Entry health={buildFailed(service) ? "fail" : "progress"} title={word(status)}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        {why ? <p className="min-w-0 flex-1 basis-60 wrap-anywhere text-secondary">{why}</p> : null}
        {waiting && upload ? <UploadAction project={project} build={upload} primary /> : null}
        <More onClick={() => onTab("deployments")}>{t("overview.seeBuild")}</More>
      </div>
      {upload ? <UploadProgress project={project} build={upload} /> : null}
    </Entry>
  )
}

/** The service's latest build and that build's latest run. */
function latestBuild({ builds, built }: ReturnType<typeof useServiceBuilds>) {
  const build = built[0]?.build
  const run = build ? runsOf(builds.data?.runs ?? [], build)[0] : undefined
  return { build, run }
}

function buildWhy(
  t: Translate,
  at: { service: Service; build?: Build; run?: BuildRun; waiting: boolean },
): string | null | undefined {
  const { service, build, run, waiting } = at
  if (!buildFailed(service))
    return waiting ? t("builds.waitingUpload", service.name) : t("overview.building")
  if (build?.outOfMemory) return t("builds.reason.OutOfMemory")
  const refused = build?.rejectedCredentials
  return (refused ? t(`builds.rejected.${refused}`) : undefined) ?? failureText(build, run)
}

/** Why an address cannot be opened: the check that failed, its DNS record, or what the person's
 * own browser met. */
function addressWhy(
  t: Translate,
  write: ReturnType<typeof useSentence>,
  { route, what }: AddressTrouble,
): string | undefined {
  const stop = route.hops.find((h) => h.status === "failed")
  if (stop) return write(stop.message)
  const { domain } = route
  if (what === "unreachable")
    return t("common.sentences", [t("browserCheck.unreachableHint"), t("browserCheck.scope")])
  if (domain?.dns === "missing") return t("domain.dns.missing", route.address)
  return domain?.dns === "elsewhere"
    ? t("domain.dns.elsewhere", t("common.list", domain.resolved ?? []))
    : undefined
}

/** An address people cannot open: where it stops, in plain words, and its fix. */
function AddressEntry({
  project,
  service,
  trouble,
  fix,
  onTab,
}: {
  project: string
  service: Service
  trouble: AddressTrouble
  fix?: Schemas.Message
  onTab: OnTab
}) {
  const t = useT()
  const write = useSentence()
  const planner = usePlanner(project)
  const { route, what, tone } = trouble
  const why = addressWhy(t, write, trouble)
  const change = route.fix
  const record =
    route.domain && route.domain.dns !== "pointsHere" && route.domain.records.length > 0
  return (
    <Entry health={tone} title={t(`verdict.trouble.${what}`, route.address)}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <div className="flex min-w-0 flex-1 basis-60 flex-col gap-1.5">
          {why ? <p className="text-secondary">{why}</p> : null}
          {fix ? (
            <p>
              <span className="font-medium">
                {t("trace.howToFix")}
                {t("common.colon")}
              </span>
              {write(fix)}
            </p>
          ) : null}
        </div>
        {change ? (
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              void planner.plan({
                title: t("trace.fixTitle", route.address),
                changes: change.changes,
                service: { kind: service.kind, name: service.name },
              })
            }
          >
            {t("trace.fix")}
          </Button>
        ) : (
          <Button variant="outline" size="sm" onClick={() => onTab("networking")}>
            {t(record ? "verdict.reach.seeRecord" : "verdict.reach.seeDetails")}
            <span className="sr-only"> {route.address}</span>
          </Button>
        )}
      </div>
      <RouteChecks route={route} />
      {planner.dialog}
    </Entry>
  )
}
