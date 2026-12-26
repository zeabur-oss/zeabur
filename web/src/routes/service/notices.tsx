// The rows above a service's numbers while there is something to say: what happened, what is under
// way, and what is wrong with a domain. The rest of a problem opens beside the page.
import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { More } from "@/components/bits"
import { DiagnosisDrawer, diagnosisKey } from "@/components/diagnoses"
import { useAddressWords } from "@/components/route-trace"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { routeOf } from "@/model/address-reach"
import { changeBefore, saidNothing } from "@/model/failure"
import { lastStops } from "@/model/recent"
import { restartsOf, statusOf, type Health, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { FailureFacts, useChangeWords } from "@/routes/service/failure"
import { NoticeRow } from "@/routes/service/numbers"
import { useCause, useGoBack, type useStanding } from "@/routes/service/standing"
import {
  BuildActions,
  HeldRelease,
  Progress,
  RollBack,
  Uploading,
  isBuilding,
} from "@/routes/service/status-card"

interface Shown {
  project: string
  service: Service
  standing: ReturnType<typeof useStanding>
  /** It has a public domain. */
  visited: boolean
  onTab: (place: ServicePlace) => void
  onDomain: (address: string) => void
}

/** The problems shown before the rest is counted. */
const SHOWN = 3

const sameProblem = (a: Schemas.Diagnosis, b: Schemas.Diagnosis) =>
  diagnosisKey(a) === diagnosisKey(b)

/** The rows, or nothing when there is nothing to say. */
export function useNotices(shown: Shown): ReactNode {
  const { project, service, standing } = shown
  const t = useT()
  const [opened, setOpened] = useState<Schemas.Diagnosis>()
  const [all, setAll] = useState(false)
  const { cause, failure } = useCause(project, service)
  const others = standing.problems.filter((d) => d !== cause)
  const list = all ? others : others.slice(0, SHOWN)
  const under = useUnderWay(shown)
  const domains = useDomainRows(shown)
  const lead = cause ? (
    <ProblemRow key="cause" d={cause} onOpen={setOpened}>
      <What {...shown} cause={cause} failure={failure} />
    </ProblemRow>
  ) : (
    under
  )
  if (!lead && list.length + domains.length === 0) return null
  const more = others.length - list.length
  return (
    <>
      {lead}
      {list.map((d) => (
        <ProblemRow key={diagnosisKey(d)} d={d} onOpen={setOpened} />
      ))}
      {domains}
      {more > 0 ? (
        <div className="px-5 py-2">
          <More edge="start" onClick={() => setAll(true)}>
            {t("common.more", more)}
          </More>
        </div>
      ) : null}
      {opened ? (
        <Opened
          {...shown}
          opened={opened}
          cause={cause}
          failure={failure}
          first={cause ?? others[0]}
          onClose={() => setOpened(undefined)}
        />
      ) : null}
    </>
  )
}

/** The diagnosis of a problem, beside the page. */
function Opened({
  project,
  service,
  standing: { trace, said, rollout },
  opened,
  cause,
  failure,
  first,
  onClose,
}: Shown & {
  opened: Schemas.Diagnosis
  cause?: Schemas.Diagnosis
  failure?: Schemas.ServiceFailure
  /** The problem that also tells of a release that waits. */
  first?: Schemas.Diagnosis
  onClose: () => void
}) {
  const t = useT()
  // A newer read of the same problem has other counts and times.
  const d = service.diagnoses?.find((now) => sameProblem(now, opened)) ?? opened
  const known = d === cause ? failure : undefined
  return (
    <DiagnosisDrawer
      d={d}
      service={service}
      project={project}
      route={routeOf(d, trace.data?.routes ?? [])}
      known={
        known ? <FailureFacts project={project} service={service} failure={known} /> : undefined
      }
      fix={known && saidNothing(known) ? t("failure.fixNoLogs") : undefined}
      also={
        d === first ? (
          <HeldRelease project={project} service={service} said={said} rollout={rollout} />
        ) : undefined
      }
      onClose={onClose}
    />
  )
}

/** One problem in a line, with the way to its diagnosis. */
export function ProblemRow({
  d,
  onOpen,
  children,
}: {
  d: Schemas.Diagnosis
  onOpen: (d: Schemas.Diagnosis) => void
  /** What it says in place of the cause. */
  children?: ReactNode
}) {
  const t = useT()
  const write = useSentence()
  return (
    <NoticeRow
      dot={<StatusDot health={d.severity} />}
      action={<More onClick={() => onOpen(d)}>{t("overview.seeDiagnosis")}</More>}
    >
      {children ?? write(d.cause)}
    </NoticeRow>
  )
}

const isDown = ({ replicas }: Service) => (replicas?.desired ?? 0) > 0 && !replicas?.ready

/** What happened, and what people notice of it. */
function What({
  service,
  visited,
  cause,
  failure,
}: Shown & { cause: Schemas.Diagnosis; failure?: Schemas.ServiceFailure }) {
  const t = useT()
  const write = useSentence()
  const words = useChangeWords()
  const before = failure && changeBefore(failure, restartsOf(service))
  const stopped = lastStops(service.pods).length > 0
  const what = before
    ? t("failure.startedAfter", words(before.change), before.minutes)
    : cause.causeUnknown
      ? t(stopped ? "overview.stopsUnexplained" : "overview.causeUnknown")
      : write(cause.cause)
  const effect = t(visited ? "overview.visitorsSee" : "overview.noneReady")
  return t("common.sentences", [
    what,
    failure?.justBefore === "nothing" ? t("failure.nothingBefore") : undefined,
    isDown(service) ? effect : undefined,
  ])
}

/** A build or a release that is under way. */
function useUnderWay({ project, service, standing, onTab }: Shown): ReactNode {
  const t = useT()
  const back = useGoBack(project, service)
  const { said, rollout } = standing
  if (isBuilding(service))
    return (
      <NoticeRow
        key="build"
        dot={<StatusDot health="progress" />}
        action={<BuildActions project={project} service={service} onTab={onTab} />}
      >
        {statusOf(service).word === "building"
          ? t("overview.building")
          : t("builds.waitingUpload", service.name)}
        <Uploading project={project} service={service} />
      </NoticeRow>
    )
  if (said.rollout.as !== "card" || !rollout) return undefined
  return (
    <NoticeRow
      key="release"
      dot={<StatusDot health={statusOf(service).health} />}
      action={
        back.plan ? undefined : (
          <RollBack project={project} service={service} plan={rollout.rollback} />
        )
      }
    >
      <Progress service={service} rollout={rollout} />
    </NoticeRow>
  )
}

/** The domains with something wrong; one that only waits for the service is not. */
function useDomainRows({ standing: { trace, said, ofDomains }, onDomain }: Shown): ReactNode[] {
  const words = useAddressWords()
  return (trace.data?.routes ?? []).flatMap((route) => {
    const { address, kind } = route
    if (kind !== "domain" || said.waiting.has(address)) return []
    const state = words(route, undefined)
    const wrong = state?.health === "fail" || state?.health === "warn" ? state : undefined
    const problem = ofDomains.get(address)
    if (!wrong && !problem) return []
    return [
      <DomainRow
        key={address}
        route={route}
        wrong={wrong}
        problem={problem}
        onOpen={() => onDomain(address)}
      />,
    ]
  })
}

const hasNoRecord = (domain: Schemas.RouteTraceView["domain"]) =>
  domain?.setup === "invalid" && domain.dns === "missing"

function DomainRow({
  route: { address, domain },
  wrong,
  problem,
  onOpen,
}: {
  route: Schemas.RouteTraceView
  wrong?: { health: Health; text: string }
  problem?: Schemas.Diagnosis
  onOpen: () => void
}) {
  const t = useT()
  const write = useSentence()
  return (
    <NoticeRow
      dot={<StatusDot health={wrong?.health ?? problem?.severity ?? "warn"} />}
      action={
        <More onClick={onOpen}>
          {t(hasNoRecord(domain) ? "domain.setUp" : "common.view")}
          <span className="sr-only"> {address}</span>
        </More>
      }
    >
      {wrong ? t("overview.domainSays", address, wrong.text) : problem && write(problem.cause)}
    </NoticeRow>
  )
}
