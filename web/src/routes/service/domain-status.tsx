import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { uptimeHistoryQuery, uptimeQuery } from "@/api/queries"
import { diagnosisAction, NextFix } from "@/components/diagnoses"
import { CertificateNote, DnsBlock, DomainTrouble } from "@/components/domain-setup"
import {
  FactValue,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
  OverviewState,
} from "@/components/overview-card"
import { useAddressState } from "@/components/route-trace"
import { useI18n, useSentence, useT } from "@/i18n"
import { formatDuration } from "@/lib/format"
import { serviceLink } from "@/lib/place"
import { needsDns } from "@/model/domains"
import type { Service } from "@/model/service"
import { waitingWords } from "@/routes/service/addresses"
import { answeredWords, millisecondsOf, reasonWords } from "@/routes/service/check-words"
import type { DomainState } from "@/routes/service/domain-states"
import { DomainWhy } from "@/routes/service/domain-why"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"

interface Props {
  project: string
  service: Service
  host?: string
  /** What the regular check opens; absent for a wildcard. */
  url?: string
  owner?: Schemas.Route
  state: DomainState
  unread: boolean
  suffixes?: string[]
}

/** What the card says first. No visitor sees the maintenance page before the domain leads here, and
 * a cause the cluster already knows says more than the regular check, which asks once a minute. */
type Lead = "maintenance" | "down" | "address"

function leadOf({ host, owner, state }: Props, setup: boolean): Lead {
  if (setup || state.waiting !== undefined) return "address"
  if (host && owner?.maintenance?.includes(host)) return "maintenance"
  return state.uptime === "down" && state.route?.status !== "failed" ? "down" : "address"
}

/** Whether people reach the domain, the one thing to do about it, and what the check measured. */
export function DomainStatus(props: Props) {
  const { project, service, url, state } = props
  const t = useT()
  const { ref, said } = useAddressState(state.route, waitingWords(t, state.waiting, service.name))
  const check = state.route?.domain ?? undefined
  const setup = check !== undefined && needsDns(check)
  const lead = leadOf(props, setup)
  const health = said?.health ?? "idle"
  const cards = {
    maintenance: {
      health: "warn",
      word: t("domainPages.inMaintenance"),
      since: t("domainPage.seesMaintenance"),
      actions: null,
    },
    down: {
      health: "fail",
      word: t("trace.unreachable"),
      since: url ? <DownFor project={project} url={url} /> : null,
      actions: <LogsLink {...props} />,
    },
    address: {
      health,
      word:
        said?.text ??
        t(
          state.loading
            ? "domain.checking"
            : props.unread
              ? "domain.checkUnread"
              : "domain.unknown",
        ),
      since: <Since {...props} health={health} setup={setup} />,
      actions: setup ? null : <Action {...props} health={health} />,
    },
  } as const
  return (
    <OverviewCard>
      <div ref={ref}>
        <OverviewState {...cards[lead]} />
        {check ? <DomainTrouble check={check} /> : null}
        {check && (setup || state.dnsOpen) ? <Dns {...props} check={check} /> : null}
        {url ? <Measured project={project} url={url} /> : null}
      </div>
    </OverviewCard>
  )
}

function Dns({ host, check, suffixes, state }: Props & { check: Schemas.DomainCheck }) {
  if (!host) return null
  return (
    <div className="border-t border-main p-4">
      <DnsBlock
        id="domain-dns"
        host={host}
        check={check}
        suffixes={suffixes}
        checked={state.checked}
        checking={state.checking}
        onCheck={() => state.onCheck(host)}
      />
    </div>
  )
}

/** The outage the regular check sees now: what it got, and for how long. */
function DownFor({ project, url }: { project: string; url: string }) {
  const t = useT()
  const { locale } = useI18n()
  const last = useQuery(uptimeHistoryQuery(project, url, "7d")).data?.outages[0]
  if (!last || last.end) return null
  const why = reasonWords(t, last.reason)
  if (!last.start) return t("domainPage.downWeek", why)
  return t("domainPage.downFor", why, formatDuration(Date.now() - Date.parse(last.start), locale))
}

/** Why the domain stands as it does, or until when its certificate is valid. */
function Since({
  project,
  service,
  state,
  health,
  setup,
}: Props & { health: string; setup: boolean }) {
  const { route, problem, unreached } = state
  if (!route) return null
  return (
    <span className="flex flex-wrap items-center gap-x-3 gap-y-1">
      {/* The DNS records below the card say what is missing. */}
      {setup ? null : <Cause route={route} state={state} health={health} />}
      <DomainWhy
        project={project}
        service={service}
        route={route}
        problem={problem}
        unreached={unreached}
      />
    </span>
  )
}

function Cause({
  route,
  state: { problem, waiting },
  health,
}: {
  route: Schemas.RouteTraceView
  state: DomainState
  health: string
}) {
  const write = useSentence()
  const hop = waiting
    ? undefined
    : route.hops.find((h) => h.status === "failed" && h.step !== "certificate")
  const cause = problem?.cause ?? hop?.message
  if (cause) return <span>{write(cause)}</span>
  return health === "ok" ? <CertificateNote certificate={route.domain?.certificate} /> : null
}

/** Whether the fix is somewhere else than on this page. */
const fixable = (problem: Schemas.Diagnosis, route: Schemas.RouteTraceView) =>
  problem.portFix != null || route.fix != null || diagnosisAction(problem).tab !== "networking"

/** The fix for what is wrong when there is one elsewhere, else another check. */
function Action({ project, service, host, state, health }: Props & { health: string }) {
  const t = useT()
  const { route, problem, checking, onCheck } = state
  if (route && problem && fixable(problem, route))
    return <NextFix d={problem} project={project} service={service} route={route} />
  // A certificate being issued ends by itself.
  if (state.loading || !host || health === "progress") return null
  return (
    <Button variant="secondary" disabled={checking} onClick={() => onCheck(host)}>
      {checking ? t("domain.checking") : t("domain.checkAgain")}
    </Button>
  )
}

function LogsLink({ project, service }: Props) {
  const t = useT()
  if (!useLogsReadable(project)) return null
  return (
    <Link
      {...serviceLink(project, service, { tab: "logs" })}
      className={buttonVariants({ variant: "secondary" })}
    >
      {t("diagnosis.action.logs")}
    </Link>
  )
}

function Measured({ project, url }: { project: string; url: string }) {
  const t = useT()
  const { locale } = useI18n()
  const domain = useQuery(uptimeQuery(project, [url])).data?.domains[0]
  const measured = domain?.measured
  if (!domain?.check || !measured) return null
  return (
    <OverviewFacts>
      {measured.answered == null ? null : (
        <OverviewFact label={t("uptime.week")}>
          <FactValue>{answeredWords(t, measured.answered, locale)}</FactValue>
        </OverviewFact>
      )}
      {measured.duration == null || measured.up === false ? null : (
        <OverviewFact label={t("uptime.duration")}>
          <FactValue>{millisecondsOf(measured.duration, locale)}</FactValue>
        </OverviewFact>
      )}
    </OverviewFacts>
  )
}
